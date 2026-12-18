//! The pure rules of the partner banners of the home page,
//! „partnerbannerek” (parity NEW-02; ADR 0009, ADR 0011 §4, ADR 0019 §5,
//! ADR 0020, ADR 0021 §6; public-api.md §6.12).
//!
//! - The list contract of `GET /api/admin/banners` ([`LIST`]): the fields a
//!   list of banners may be sorted on and the filters it takes. Banners come
//!   in the editors' order, by `position`, as the home page shows them
//!   (public-api.md §7.15).
//! - The fields of a banner save ([`BannerInput::check`]), in the order of the
//!   banner form: the image, a path of the media library whose file is an
//!   image ([`check_image`]); the alternative text, 1 to [`ALT_MAX_CHARS`]
//!   characters; the link, 1 to [`LINK_MAX_CHARS`] characters, a path of the
//!   public site or an absolute `http` or `https` address ([`check_link`]);
//!   the display height, none or [`HEIGHT_MIN`] to [`HEIGHT_MAX`] pixels; and
//!   whether the home page shows the banner. Every limit and CHECK of the
//!   `banners` table is checked here, so a value that the database would
//!   refuse is a field error first, never a server error (SHR-13).
//! - The revision snapshot of a banner ([`BannerRevision`], version 1), which
//!   every create and update writes (ADR 0011 §4).
//!
//! **The order** is not a field of the form. The live banners hold the
//! dense positions `0..n-1` (ADR 0082): a create and a restore put the
//! banner last, a delete closes its gap, and „Fel” and „Le” move a banner
//! among the live ones (`POST /api/admin/banners/{id}/move`, its index in
//! [`MOVE_INDEX_FIELD`]), with the generic plan of `super::tree`: the banners
//! are one list, the children of no parent, renumbered `0..n-1` in two
//! steps. A change of place is no content update (ADR 0082, which extends
//! ADR 0080 §2 to the banners), so the snapshot holds no position: the place
//! of a banner is none of the fields that its form edits and its
//! „Előzmények” panel shows.
//!
//! **The image is a media-library file**, not an owned file (ADR 0011 §6,
//! ADR 0015 §5): the banner stores the file's path below `media.root`, the
//! `id` of the media library's entry (`uploads/partnerek/logo.png`), which
//! the admin's picker hands over, and no purge removes it. The path is kept
//! byte for byte, never trimmed or normalised, because it names a file
//! whose name the library keeps as the volume has it
//! (`super::media_paths`). Whether the file is still there is not a rule of
//! the save: the library may rename or delete it later whatever the save
//! saw, as it may every file that content links to.
//!
//! The terms are ADR 0021 §6's: the screen is „Partnerbannerek”, a banner a
//! „partnerbanner”.

use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError, FieldRule, NUL},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    media_paths::UploadsPath,
    media_rules::ImageExtension,
    menu,
    revision::RevisionSnapshot,
    storage_rules::library_file_url,
};

/// The image field of a banner save, as the request DTO spells it
/// (`dtos::admin::banners::BannerRequest`), and its column: the media
/// library's path of the image.
pub const IMAGE_FIELD: &str = "image";

/// The alternative text of the image, and its column.
pub const ALT_FIELD: &str = "alt";

/// The path or address that the banner links, and its column.
pub const LINK_FIELD: &str = "link";

/// The display height in CSS pixels, and its column.
pub const HEIGHT_FIELD: &str = "height";

/// Whether the home page shows the banner, and its column.
pub const VISIBLE_FIELD: &str = "visible";

/// The member of a move's body that says where the banner goes among the
/// live banners, from 0 (`dtos::admin::banners::BannerMoveRequest`).
pub const MOVE_INDEX_FIELD: &str = "index";

/// The most characters of an image's path: Linux's `PATH_MAX`, 4096 bytes,
/// which no path that the volume holds exceeds, and so no character count
/// either. The column is `text`, so the domain sets the limit (SHR-13).
pub const IMAGE_MAX_CHARS: usize = 4096;

/// The most characters of the alternative text, once trimmed: a short
/// description of the image, the limit of the other one-line texts of the
/// admin (ADR 0009, "Column types").
pub const ALT_MAX_CHARS: usize = 255;

/// The most characters of the link, once trimmed: room for an address with
/// a long query, as browsers and servers commonly take 2,048 characters.
pub const LINK_MAX_CHARS: usize = 2048;

/// The least display height in CSS pixels (`banners_height_in_range`).
pub const HEIGHT_MIN: i64 = 1;

/// The greatest display height in CSS pixels (`banners_height_in_range`):
/// above any banner of the home page, whose tallest today is far below it.
pub const HEIGHT_MAX: i64 = 1000;

/// Checks the image of a banner save: the path of an image of the media
/// library, kept as sent.
///
/// - `raw`: the path as the request sent it, such as
///   `uploads/partnerek/logo.png`: the `id` of a media-library entry.
///
/// A path that is empty or only white space is missing. Otherwise it is
/// checked untrimmed (the module documentation says why), so a path with
/// white space at an end that names no file of the library is refused.
///
/// # Errors
///
/// The [`FieldError`] on [`IMAGE_FIELD`] of the first rule that the path
/// breaks: [`FieldRule::Required`] for an empty one,
/// [`FieldRule::InvalidCharacter`] for one with [`NUL`],
/// [`FieldRule::TooLong`] above [`IMAGE_MAX_CHARS`] characters, and
/// [`FieldRule::InvalidLibraryImage`] for one that the media library cannot
/// hold (`super::media_paths::UploadsPath`), that is `uploads` itself, or
/// whose file name has no image's extension
/// (`super::media_rules::ImageExtension`).
pub fn check_image(raw: &str) -> Result<String, FieldError> {
    let refused = |rule| Err(FieldError::new(IMAGE_FIELD, rule));
    if input::trim(raw).is_empty() {
        return refused(FieldRule::Required);
    }
    if raw.contains(NUL) {
        return refused(FieldRule::InvalidCharacter);
    }
    if input::char_count(raw) > IMAGE_MAX_CHARS {
        return refused(FieldRule::TooLong {
            max: IMAGE_MAX_CHARS,
        });
    }
    let Ok(path) = UploadsPath::parse(raw) else {
        return refused(FieldRule::InvalidLibraryImage);
    };
    // `uploads` alone is the library's folder, not a file in it.
    if path.segments().count() < 2 || ImageExtension::from_file_name(path.name()).is_err() {
        return refused(FieldRule::InvalidLibraryImage);
    }
    Ok(raw.to_owned())
}

/// Checks the link of a banner save: a path of the public site or an
/// absolute `http` or `https` address, trimmed.
///
/// - `raw`: the link as the request sent it.
///
/// The two shapes are the menu's (ADR 0018 §3.2, ADR 0077 §2): a path that
/// starts with a single `/` and holds no white space or control character
/// (`super::menu::is_internal_link`; today's banners link `/pages/<slug>`,
/// public-api.md §6.12), or an address with a host
/// (`super::menu::is_external_link`). Otherwise the link is stored as
/// typed, so the editor sees the address that the site gets.
///
/// # Errors
///
/// The [`FieldError`] on [`LINK_FIELD`] of `super::input::required_text`
/// ([`LINK_MAX_CHARS`]), then [`FieldRule::InvalidLink`] for a link of
/// neither shape.
pub fn check_link(raw: &str) -> Result<String, FieldError> {
    let link = input::required_text(LINK_FIELD, raw, LINK_MAX_CHARS)?;
    if menu::is_internal_link(&link) || menu::is_external_link(&link) {
        Ok(link)
    } else {
        Err(FieldError::new(LINK_FIELD, FieldRule::InvalidLink))
    }
}

/// The root-relative address of a banner's image, `/storage/uploads/...`,
/// which the admin shows (ADR 0015 §3, "Media URLs in the admin API"): each
/// segment of the stored path percent-encoded
/// (`super::storage_rules::library_file_url`).
///
/// - `image`: the stored path, such as `uploads/partnerek/logo.png`.
///
/// `None` for a stored value that is no path of the media library, which
/// [`check_image`] keeps out of every save; the admin then shows the image
/// as missing rather than an address that leads nowhere.
#[must_use]
pub fn image_src(image: &str) -> Option<String> {
    UploadsPath::parse(image)
        .ok()
        .map(|path| library_file_url(&path))
}

/// The fields of a banner save, checked: what a create or an update writes,
/// and nothing else (parity SHR-10). A create's position is the model's to
/// choose (last), and an update keeps it.
///
/// The only way to build one is [`BannerInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BannerInput {
    /// The media library's path of the image ([`check_image`]).
    image: String,
    /// The trimmed alternative text, 1 to [`ALT_MAX_CHARS`] characters.
    alt: String,
    /// The trimmed link ([`check_link`]).
    link: String,
    /// The display height, [`HEIGHT_MIN`] to [`HEIGHT_MAX`], or `None`.
    height: Option<i32>,
    /// Whether the home page shows the banner.
    visible: bool,
}

impl BannerInput {
    /// Checks the fields of a banner save, in the order the banner form shows
    /// them, and returns the values to store.
    ///
    /// - `image`: the image's path as the request sent it ([`check_image`]).
    /// - `alt`: the alternative text as the request sent it.
    /// - `link`: the link as the request sent it ([`check_link`]).
    /// - `height`: the display height in CSS pixels, `None` for the image's
    ///   natural height.
    /// - `visible`: whether the home page shows the banner.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the image
    /// ([`check_image`]), the alternative text when it is empty, holds
    /// U+0000 or is longer than [`ALT_MAX_CHARS`] characters
    /// (`super::input::required_text`), the link ([`check_link`]), then a
    /// height outside [`HEIGHT_MIN`] to [`HEIGHT_MAX`]
    /// ([`FieldRule::OutOfRange`]).
    pub fn check(
        image: &str,
        alt: &str,
        link: &str,
        height: Option<i64>,
        visible: bool,
    ) -> Result<Self, FieldError> {
        let image = check_image(image)?;
        let alt = input::required_text(ALT_FIELD, alt, ALT_MAX_CHARS)?;
        let link = check_link(link)?;
        let height = height
            .map(|height| {
                let height = input::whole_number(HEIGHT_FIELD, height, HEIGHT_MIN, HEIGHT_MAX)?;
                // Within 1 to 1000, so it fits; the fallback keeps the
                // conversion total.
                Ok(i32::try_from(height).unwrap_or(i32::MAX))
            })
            .transpose()?;
        Ok(Self {
            image,
            alt,
            link,
            height,
            visible,
        })
    }

    /// The checked path of the image.
    #[must_use]
    pub fn image(&self) -> &str {
        &self.image
    }

    /// The checked alternative text.
    #[must_use]
    pub fn alt(&self) -> &str {
        &self.alt
    }

    /// The checked link.
    #[must_use]
    pub fn link(&self) -> &str {
        &self.link
    }

    /// The checked display height, `None` for the natural height.
    #[must_use]
    pub const fn height(&self) -> Option<i32> {
        self.height
    }

    /// Whether the home page shows the banner.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }
}

/// The revision snapshot of a banner (ADR 0011 §4): the five fields of its
/// form as stored after the save.
///
/// Version 1. The image is the media library's path, the value that the
/// form's input takes, so a revert loads it unchanged; it is no owned file,
/// so it is in no file-owner registry and the history sends it as stored.
/// The position is left out: a move is no content update (ADR 0082), and
/// the order shows on the list. The audit columns are the revision's own
/// `created_at` and `created_by`. The model builds the snapshot from the
/// stored row (`models::banners::Model::revision_snapshot`), never from the
/// request, so a revision is always the record as the database holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BannerRevision {
    /// The media library's path of the image.
    pub image: String,
    /// The alternative text.
    pub alt: String,
    /// The link.
    pub link: String,
    /// The display height in CSS pixels, `null` for the natural height.
    pub height: Option<i32>,
    /// Whether the home page shows the banner.
    pub visible: bool,
}

impl RevisionSnapshot for BannerRevision {
    const ENTITY_TYPE: &'static str = "banners";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[
        IMAGE_FIELD,
        ALT_FIELD,
        LINK_FIELD,
        HEIGHT_FIELD,
        VISIBLE_FIELD,
    ];
}

/// What the admin list of banners accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `position`, the editors' order; `alt` and `link`, text in
///   the Hungarian alphabet (ADR 0020 §4); `height` and `visible`; and `id`,
///   which ra-core sorts on when a screen sets no sort of its own.
/// - Default order: by position, as the home page shows the banners
///   (public-api.md §7.15), then by id descending (SHR-03), which orders
///   only the trash, whose rows may share a position: the live positions are
///   unique (`banners_live_position`).
/// - Filters: `id`, the banners that a record refers to, read through
///   ra-core's `getMany`; the search box, `q`, over the alternative text,
///   the link and the image's path, the banner's text columns (SHR-04); and
///   `trashed`, the „Lomtár” filter (ADR 0011 §8).
///
/// The field names are those of the banner DTO
/// (`dtos::admin::banners::BannerResponse`), because ra-core sorts on a
/// record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::plain("position", "position"),
        SortKey::text("alt", "alt"),
        SortKey::text("link", "link"),
        SortKey::plain("height", "height"),
        SortKey::plain("visible", "visible"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "position",
    default_direction: Direction::Asc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["alt", "link", "image"]),
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        input::{char_count, trim},
        list_query::{Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse},
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    /// The refusal of `field` for `rule`.
    fn refused<T>(field: &'static str, rule: FieldRule) -> Result<T, FieldError> {
        Err(FieldError::new(field, rule))
    }

    /// A banner save with these fields and the others valid.
    fn check_with(
        image: &str,
        alt: &str,
        link: &str,
        height: Option<i64>,
    ) -> Result<BannerInput, FieldError> {
        BannerInput::check(image, alt, link, height, true)
    }

    #[test]
    fn a_valid_save_keeps_the_path_and_trims_the_texts() {
        let input = BannerInput::check(
            "uploads/partnerek/Logó (új).PNG",
            "  Partner iskola \n",
            "\u{feff} /pages/partner ",
            Some(120),
            false,
        )
        .expect("valid");
        assert_eq!(input.image(), "uploads/partnerek/Logó (új).PNG");
        assert_eq!(input.alt(), "Partner iskola");
        assert_eq!(input.link(), "/pages/partner");
        assert_eq!(input.height(), Some(120));
        assert!(!input.visible());
        let natural = check_with("uploads/a.webp", "a", "https://example.org/", None).expect("ok");
        assert_eq!(natural.height(), None);
        assert!(natural.visible());
    }

    #[test]
    fn the_image_is_an_image_of_the_media_library() {
        for path in [
            "uploads/a.jpg",
            "uploads/a.JPEG",
            "uploads/régi/b.jfif",
            "uploads/x/y/z.png",
            "uploads/c.gif",
            "uploads/d.webp",
            "uploads/100%.png",
        ] {
            assert_eq!(check_image(path), Ok(path.to_owned()), "{path}");
        }
        for path in [
            // The library's folder itself, and paths outside it.
            "uploads",
            "uploads/",
            "posts_images/a.jpg",
            "/uploads/a.jpg",
            "/storage/uploads/a.jpg",
            "https://example.org/uploads/a.jpg",
            // Paths that the library never holds.
            "uploads//a.jpg",
            "uploads/../a.jpg",
            "uploads/.hidden.png",
            "uploads/a%2Fb.png",
            "uploads\\a.png",
            // Files that are no images.
            "uploads/a.pdf",
            "uploads/a.svg",
            "uploads/png",
            "uploads/a.png/",
            // White space at an end is part of the path, which the
            // library does not hold.
            " uploads/a.png",
        ] {
            assert_eq!(
                check_image(path),
                refused(IMAGE_FIELD, FieldRule::InvalidLibraryImage),
                "{path}"
            );
        }
    }

    #[test]
    fn the_image_is_required_holds_no_nul_and_has_at_most_4096_characters() {
        for path in ["", "   ", "\u{feff}"] {
            assert_eq!(
                check_image(path),
                refused(IMAGE_FIELD, FieldRule::Required),
                "{path:?}"
            );
        }
        assert_eq!(
            check_image("uploads/a\0.png"),
            refused(IMAGE_FIELD, FieldRule::InvalidCharacter)
        );
        // 4,096 characters, in segments of at most 255 bytes.
        let segment = "é".repeat(100);
        let mut longest = String::from("uploads");
        while char_count(&longest) + 1 + 100 + 4 <= IMAGE_MAX_CHARS {
            longest.push('/');
            longest.push_str(&segment);
        }
        let filler = IMAGE_MAX_CHARS - char_count(&longest) - 1 - 4;
        longest.push('/');
        longest.push_str(&"a".repeat(filler));
        longest.push_str(".png");
        assert_eq!(char_count(&longest), IMAGE_MAX_CHARS);
        assert_eq!(check_image(&longest), Ok(longest.clone()));
        let too_long = longest.replacen(".png", "a.png", 1);
        assert_eq!(
            check_image(&too_long),
            refused(
                IMAGE_FIELD,
                FieldRule::TooLong {
                    max: IMAGE_MAX_CHARS
                }
            )
        );
    }

    #[test]
    fn the_image_address_is_root_relative_and_percent_encoded() {
        assert_eq!(
            image_src("uploads/partnerek/logo.png").as_deref(),
            Some("/storage/uploads/partnerek/logo.png")
        );
        assert_eq!(
            image_src("uploads/régi képek/Logó (új).PNG").as_deref(),
            Some("/storage/uploads/r%C3%A9gi%20k%C3%A9pek/Log%C3%B3%20%28%C3%BAj%29.PNG")
        );
        // A stored value that no save writes shows as a missing image.
        for stored in [
            "",
            "posts_images/a.png",
            "uploads/../a.png",
            "/uploads/a.png",
        ] {
            assert_eq!(image_src(stored), None, "{stored}");
        }
    }

    #[test]
    fn the_link_is_a_path_of_the_site_or_an_http_address() {
        for link in [
            "/pages/partner",
            "/",
            "/hirek?oldal=2#alja",
            "https://example.org",
            "http://example.org/a b".replace(' ', "%20").as_str(),
            "HTTPS://Example.org/Ő",
        ] {
            assert_eq!(check_link(link), Ok(link.to_owned()), "{link}");
        }
        for link in [
            "pages/partner",
            "//example.org/a",
            "/\\example.org",
            "/a b",
            "mailto:a@example.org",
            "javascript:alert(1)",
            "ftp://example.org/",
            "https:///example.org",
            "http:example.org",
            "https://",
            "https://exa mple.org",
        ] {
            assert_eq!(
                check_link(link),
                refused(LINK_FIELD, FieldRule::InvalidLink),
                "{link}"
            );
        }
        assert_eq!(check_link("  "), refused(LINK_FIELD, FieldRule::Required));
        assert_eq!(
            check_link("/a\0"),
            refused(LINK_FIELD, FieldRule::InvalidCharacter)
        );
        let longest = format!("/{}", "ő".repeat(LINK_MAX_CHARS - 1));
        assert_eq!(check_link(&longest), Ok(longest.clone()));
        assert_eq!(
            check_link(&format!("{longest}a")),
            refused(
                LINK_FIELD,
                FieldRule::TooLong {
                    max: LINK_MAX_CHARS
                }
            )
        );
    }

    #[test]
    fn the_alt_text_is_required_trimmed_and_at_most_255_characters() {
        let image = "uploads/a.png";
        for alt in ["", " \t", "\u{feff}"] {
            assert_eq!(
                check_with(image, alt, "/", None),
                refused(ALT_FIELD, FieldRule::Required),
                "{alt:?}"
            );
        }
        let longest = "ű".repeat(ALT_MAX_CHARS);
        assert_eq!(
            check_with(image, &format!(" {longest} "), "/", None).map(|input| input.alt),
            Ok(longest.clone())
        );
        assert_eq!(
            check_with(image, &format!("{longest}a"), "/", None),
            refused(ALT_FIELD, FieldRule::TooLong { max: ALT_MAX_CHARS })
        );
        assert_eq!(
            check_with(image, "a\0", "/", None),
            refused(ALT_FIELD, FieldRule::InvalidCharacter)
        );
    }

    #[test]
    fn the_height_is_none_or_one_to_a_thousand_pixels() {
        for height in [HEIGHT_MIN, 2, 999, HEIGHT_MAX] {
            assert_eq!(
                check_with("uploads/a.png", "a", "/", Some(height)).map(|input| input.height),
                Ok(Some(i32::try_from(height).expect("small"))),
                "{height}"
            );
        }
        for height in [i64::MIN, -1, 0, 1001, i64::from(i32::MAX) + 1, i64::MAX] {
            assert_eq!(
                check_with("uploads/a.png", "a", "/", Some(height)),
                refused(
                    HEIGHT_FIELD,
                    FieldRule::OutOfRange {
                        min: HEIGHT_MIN,
                        max: HEIGHT_MAX
                    }
                ),
                "{height}"
            );
        }
    }

    #[test]
    fn the_first_refused_field_in_the_form_order_is_the_answer() {
        // Every field is wrong: the image comes first, then the alt text,
        // the link and the height.
        assert_eq!(
            check_with("x", "", "nowhere", Some(0)).map_err(|error| error.field),
            Err(IMAGE_FIELD)
        );
        assert_eq!(
            check_with("uploads/a.png", "", "nowhere", Some(0)).map_err(|error| error.field),
            Err(ALT_FIELD)
        );
        assert_eq!(
            check_with("uploads/a.png", "a", "nowhere", Some(0)).map_err(|error| error.field),
            Err(LINK_FIELD)
        );
        assert_eq!(
            check_with("uploads/a.png", "a", "/", Some(0)).map_err(|error| error.field),
            Err(HEIGHT_FIELD)
        );
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_the_five_form_fields() {
        check_snapshot_type::<BannerRevision>().expect("a valid snapshot type");
        assert_eq!(BannerRevision::ENTITY_TYPE, "banners");
        assert_eq!(BannerRevision::SCHEMA_VERSION, 1);
        assert!(BannerRevision::UPCASTS.is_empty());
        assert_eq!(BannerRevision::REFERENCES, []);
        assert_eq!(BannerRevision::RICH_TEXT_FIELDS, &[] as &[&str]);
        let revision = BannerRevision {
            image: "uploads/partnerek/logo.png".to_owned(),
            alt: "Partner".to_owned(),
            link: "/pages/partner".to_owned(),
            height: None,
            visible: true,
        };
        let stored = snapshot_object(&revision).expect("the allow-list");
        // No position: a move is no content update (ADR 0082).
        assert_eq!(
            Value::Object(stored.clone()),
            json!({
                "image": "uploads/partnerek/logo.png",
                "alt": "Partner",
                "link": "/pages/partner",
                "height": null,
                "visible": true,
            })
        );
        assert_eq!(
            read_snapshot::<BannerRevision>(1, Value::Object(stored)),
            Ok(revision)
        );
    }

    #[test]
    fn the_banner_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn banners_are_listed_in_the_editors_order_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!(query.page, 1);
        assert_eq!(query.per_page, 25);
        assert!(!query.in_trash());
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "position",
                    collation: Collation::Default,
                    direction: Direction::Asc,
                },
                TIE_BREAK,
            ]
        );
    }

    #[test]
    fn the_shown_fields_but_the_image_are_sortable() {
        for (field, collation) in [
            ("position", Collation::Default),
            ("alt", Collation::Hungarian),
            ("link", Collation::Hungarian),
            ("height", Collation::Default),
            ("visible", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=DESC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Desc);
        }
        // The image is a thumbnail on the list; the audit columns are not
        // shown.
        for field in [
            "image",
            "image_src",
            "created_at",
            "updated_at",
            "deleted_at",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_ids_the_search_box_and_the_trash_filter_the_banners() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        let searched = parse(&LIST, Some("q=logo")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["alt", "link", "image"]
        );
        assert!(
            parse(&LIST, Some("trashed=true"))
                .expect("the trash")
                .in_trash()
        );
        for param in ["visible", "position", "alt", "deleted_at"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    /// One segment of a media-library path that the library holds: plain
    /// characters, accents and spaces, no leading dot.
    fn segment() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9áéőű_ -]{0,20}".prop_map(|rest| format!("x{rest}"))
    }

    /// A path of an image that the media library holds: `uploads`, up to
    /// three folders and a file name with an image's extension, in either
    /// case.
    fn library_image_path() -> impl Strategy<Value = String> {
        (
            proptest::collection::vec(segment(), 0..4),
            segment(),
            proptest::sample::select(ImageExtension::ALL.map(ImageExtension::as_str).to_vec()),
            any::<bool>(),
        )
            .prop_map(|(folders, name, extension, upper)| {
                let mut path = String::from("uploads");
                for folder in &folders {
                    path.push('/');
                    path.push_str(folder);
                }
                path.push('/');
                path.push_str(&name);
                path.push('.');
                if upper {
                    path.push_str(&extension.to_uppercase());
                } else {
                    path.push_str(extension);
                }
                path
            })
    }

    /// Any text, or a path of an image of the library, which any text
    /// almost never is.
    fn any_image_text() -> impl Strategy<Value = String> {
        prop_oneof![any::<String>(), library_image_path()]
    }

    proptest! {
        #[test]
        fn a_library_image_path_is_kept_byte_for_byte(path in library_image_path()) {
            prop_assert_eq!(check_image(&path), Ok(path.clone()));
        }

        #[test]
        fn an_accepted_image_is_a_library_path_of_an_image(raw in any_image_text()) {
            if let Ok(image) = check_image(&raw) {
                prop_assert_eq!(&image, &raw);
                let path = UploadsPath::parse(&image).expect("a library path");
                prop_assert!(path.segments().count() >= 2);
                prop_assert!(ImageExtension::from_file_name(path.name()).is_ok());
            }
        }

        #[test]
        fn an_image_address_decodes_to_the_stored_path(raw in any_image_text()) {
            if UploadsPath::parse(&raw).is_ok() {
                let src = image_src(&raw).expect("a library path has an address");
                let rest = src.strip_prefix("/storage/").expect("root-relative");
                let decoded = rest
                    .split('/')
                    .map(|segment| {
                        percent_encoding::percent_decode_str(segment)
                            .decode_utf8()
                            .expect("UTF-8")
                            .into_owned()
                    })
                    .collect::<Vec<_>>()
                    .join("/");
                prop_assert_eq!(decoded, raw);
            } else {
                prop_assert_eq!(image_src(&raw), None);
            }
        }

        #[test]
        fn a_link_is_accepted_exactly_in_one_of_the_two_shapes(raw in any::<String>()) {
            let checked = check_link(&raw);
            match input::required_text(LINK_FIELD, &raw, LINK_MAX_CHARS) {
                Err(error) => prop_assert_eq!(checked, Err(error)),
                Ok(text) if menu::is_internal_link(&text) || menu::is_external_link(&text) => {
                    prop_assert_eq!(checked, Ok(text));
                }
                Ok(_) => prop_assert_eq!(checked, refused(LINK_FIELD, FieldRule::InvalidLink)),
            }
        }

        #[test]
        fn a_site_path_link_is_accepted_trimmed(rest in "[a-z0-9/_.-]{0,60}", pad in " {0,3}") {
            let link = format!("/x{rest}");
            prop_assert_eq!(check_link(&format!("{pad}{link}{pad}")), Ok(link));
        }

        #[test]
        fn a_save_checks_each_field_with_its_own_rule(
            alt in any::<String>(),
            height in proptest::option::of(any::<i64>()),
            visible in any::<bool>(),
        ) {
            let checked = BannerInput::check("uploads/a.png", &alt, "/", height, visible);
            let alt_rule = input::required_text(ALT_FIELD, &alt, ALT_MAX_CHARS);
            let height_rule = height
                .map(|value| input::whole_number(HEIGHT_FIELD, value, HEIGHT_MIN, HEIGHT_MAX))
                .transpose();
            match (alt_rule, height_rule) {
                (Err(error), _) | (Ok(_), Err(error)) => prop_assert_eq!(checked, Err(error)),
                (Ok(trimmed), Ok(height)) => {
                    let input = checked.expect("valid");
                    prop_assert_eq!(input.alt(), trimmed.as_str());
                    prop_assert_eq!(input.alt(), trim(&alt));
                    prop_assert_eq!(input.height().map(i64::from), height);
                    prop_assert_eq!(input.visible(), visible);
                }
            }
        }
    }
}
