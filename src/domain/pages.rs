//! The pure rules of the information pages, „oldalak” (parity PAGE-01,
//! PAGE-02; ADR 0011 §4, ADR 0018 §2, ADR 0020).
//!
//! - The list contract of `GET /api/admin/pages` ([`LIST`]): the fields a
//!   list of pages may be sorted on and the filters it takes, „Nincs
//!   menüpontja” and the trash filter among them (ADR 0011 §8, ADR 0018 §2.5).
//! - The properties of a page save ([`PageInput::check`]): a title of
//!   [`TITLE_MIN_CHARS`] to [`TITLE_MAX_CHARS`] characters, the URL-név
//!   (slug), an internal note of at most [`INTERNAL_NOTE_MAX_CHARS`] and an
//!   SEO description of at most [`SEO_DESCRIPTION_MAX_CHARS`] characters,
//!   all trimmed and checked with the shared input rules of `super::input`
//!   (SHR-09, SHR-13), and the „Közzétéve” switch (ADR 0018 §2.1, §2.2).
//!   Every limit of the `pages` table is checked here, so a value the
//!   database would refuse is a field error first, never a server error.
//!   The one rule this cannot check, a slug that a live page already has, is
//!   the live-slug index's (`pages_live_slug_key`): the model turns its
//!   refusal into the `409` of the write.
//! - The slug of a save: the typed one, or, when the field of a create is
//!   left empty, none, and the model derives it from the title with
//!   `super::slug` (ADR 0018 §2.3, "If the slug is left empty on create").
//!   An edit states its slug ([`PageSave::Edit`]): an empty one is refused
//!   as a required field. The slug is a field of its own, so a changed title
//!   never changes a stored slug (parity PAGE-01).
//! - The revision snapshot of a page ([`PageRevision`], version 2, with the
//!   page's body), which every create and update writes (ADR 0011 §4), and
//!   the reading of version 1, which had no body ([`add_empty_content`]).
//! - What the `create` entry of a copy of a page (Clone, ADR 0018 §2.4)
//!   holds beside its own: the source page's id under [`CLONE_SOURCE_KEY`]
//!   ([`clone_entry_details`], ADR 0011 §5). The copy's slug is
//!   `super::slug::clone_slug`'s.
//!
//! The body, [`CONTENT_FIELD`], is no property of [`PageInput`]: an edit
//! brings it beside the properties, and the content write service checks
//! and stores it (`models::content`, ADR 0013 §5), as for the posts.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{
    input::{self, FieldError},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    revision::{RevisionSnapshot, SnapshotObject, UpcastStep, UpcastStepError},
    slug::{self, SLUG_MAX_CHARS},
};

/// The title field of a page save, as the request DTO spells it
/// (`dtos::admin::pages::PageRequest`), and the column it is stored in.
pub const TITLE_FIELD: &str = "title";

/// The URL-név field of a page save and its column.
pub const SLUG_FIELD: &str = "slug";

/// The internal note field of a page save and its column: shown only in the
/// admin (ADR 0018 §2.1).
pub const INTERNAL_NOTE_FIELD: &str = "internal_note";

/// The SEO description field of a page save and its column.
pub const SEO_DESCRIPTION_FIELD: &str = "seo_description";

/// The „Közzétéve” switch of a page save and its column; `false` is a hidden
/// page (ADR 0018 §2.2).
pub const PUBLISHED_FIELD: &str = "published";

/// The body of a page, the rich-text editor's HTML, as an edit's request
/// spells it (`dtos::admin::pages::PageEditRequest`), the column it is
/// stored in and the member of its revision snapshot. A refused body is a
/// `422` on this field (ADR 0094).
pub const CONTENT_FIELD: &str = "content";

/// The fewest characters a page's title has, once trimmed: backend1's rule
/// (ADR 0018 §2.1).
pub const TITLE_MIN_CHARS: usize = 2;

/// The most characters a page's title has, once trimmed (ADR 0018 §2.1).
pub const TITLE_MAX_CHARS: usize = 255;

/// The most characters a page's internal note has, once trimmed (ADR 0018
/// §2.1).
pub const INTERNAL_NOTE_MAX_CHARS: usize = 255;

/// The most characters a page's SEO description has, once trimmed: search
/// engines show roughly the first 150 to 160 (ADR 0018 §2.1).
pub const SEO_DESCRIPTION_MAX_CHARS: usize = 300;

/// Which save a page's properties are checked for: the slug rule of the two
/// differs (ADR 0018 §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageSave {
    /// `POST /api/admin/pages`: a slug left empty asks the model to make one
    /// from the title.
    Create,
    /// `PUT /api/admin/pages/{id}`: the slug is required. ADR 0018 §2.3 makes
    /// a slug from the title only "if the slug is left empty on create", so
    /// an edit never moves a page to an address that its title gives.
    Edit,
}

/// Why a page save was refused before the database was asked, by
/// [`PageInput::check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PageInputError {
    /// A field broke one of the rules that every resource shares.
    #[error(transparent)]
    Field(#[from] FieldError),
    /// The typed slug holds a character other than the lowercase letters `a`
    /// to `z`, the digits and `-` (`super::slug::is_slug`), which the
    /// `pages_slug_format` CHECK would refuse. A code of its own
    /// (`page.slug_invalid`), because only a page has a slug, and its
    /// message says which characters it takes.
    #[error("{SLUG_FIELD} may hold only the lowercase letters a to z, the digits and hyphens")]
    SlugInvalid,
}

/// The properties of a page save, checked and trimmed: what a create or an
/// update writes, and nothing else (parity SHR-10).
///
/// The only way to build one is [`PageInput::check`], so a value that reaches
/// the model has passed every rule; its fields are private for that reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PageInput {
    /// The trimmed title, [`TITLE_MIN_CHARS`] to [`TITLE_MAX_CHARS`]
    /// characters, without U+0000.
    title: String,
    /// The trimmed typed slug, 1 to [`SLUG_MAX_CHARS`] characters that
    /// `super::slug::is_slug` takes; `None` when the field of a create was
    /// left empty, never for an edit.
    slug: Option<String>,
    /// The trimmed internal note, 1 to [`INTERNAL_NOTE_MAX_CHARS`]
    /// characters, without U+0000; `None` for none, never `Some("")`.
    internal_note: Option<String>,
    /// The trimmed SEO description, 1 to [`SEO_DESCRIPTION_MAX_CHARS`]
    /// characters, without U+0000; `None` for none, never `Some("")`.
    seo_description: Option<String>,
    /// Whether the page is published after the save.
    published: bool,
}

impl PageInput {
    /// Checks the properties of a page save, in the order the page form shows
    /// them, and returns the values to store.
    ///
    /// - `save`: whether the properties create a page or edit one, which
    ///   decides the rule of an empty slug.
    /// - `title`: the title as the request sent it.
    /// - `slug`: the URL-név as the request sent it; `None` when it sent
    ///   `null`. Empty once trimmed, or `None`, asks the model of a
    ///   [`PageSave::Create`] to derive the slug from the title (ADR 0018
    ///   §2.3); for a [`PageSave::Edit`] it is a required field left empty.
    /// - `internal_note`: the internal note as the request sent it; `None`
    ///   when it sent `null` or left the member out.
    /// - `seo_description`: the SEO description as the request sent it;
    ///   `None` when it sent `null` or left the member out.
    /// - `published`: whether the page is published after the save. Any
    ///   account that may edit pages may publish one (ADR 0018 §2.5), so it
    ///   has no rule.
    ///
    /// The texts are trimmed, and the two optional ones keep their line
    /// breaks. An optional text that is empty once trimmed is none (SHR-09).
    /// A typed slug is stored as typed, once trimmed: it is never lowercased
    /// or otherwise changed, so the editor sees the address that the save
    /// gives.
    ///
    /// # Errors
    ///
    /// The [`PageInputError`] of the first field that breaks a rule: the
    /// title (`super::input::required_text_between`, [`TITLE_MIN_CHARS`],
    /// [`TITLE_MAX_CHARS`]), the slug (`super::input::optional_text` for a
    /// create, `super::input::required_text` for an edit, [`SLUG_MAX_CHARS`],
    /// then [`PageInputError::SlugInvalid`]), the internal note and the SEO
    /// description (`super::input::optional_text`,
    /// [`INTERNAL_NOTE_MAX_CHARS`], [`SEO_DESCRIPTION_MAX_CHARS`]).
    pub fn check(
        save: PageSave,
        title: &str,
        slug: Option<&str>,
        internal_note: Option<&str>,
        seo_description: Option<&str>,
        published: bool,
    ) -> Result<Self, PageInputError> {
        let title =
            input::required_text_between(TITLE_FIELD, title, TITLE_MIN_CHARS, TITLE_MAX_CHARS)?;
        // The shared rules first, so that a NUL and a long slug are refused
        // as in every other field; the slug's own form after them.
        let slug = match save {
            PageSave::Create => input::optional_text(SLUG_FIELD, slug, SLUG_MAX_CHARS)?,
            // `null` reads as an empty text: either is a required field left
            // empty, `field_required` at the slug input.
            PageSave::Edit => Some(input::required_text(
                SLUG_FIELD,
                slug.unwrap_or_default(),
                SLUG_MAX_CHARS,
            )?),
        };
        if slug.as_deref().is_some_and(|slug| !slug::is_slug(slug)) {
            return Err(PageInputError::SlugInvalid);
        }
        Ok(Self {
            title,
            slug,
            internal_note: input::optional_text(
                INTERNAL_NOTE_FIELD,
                internal_note,
                INTERNAL_NOTE_MAX_CHARS,
            )?,
            seo_description: input::optional_text(
                SEO_DESCRIPTION_FIELD,
                seo_description,
                SEO_DESCRIPTION_MAX_CHARS,
            )?,
            published,
        })
    }

    /// The checked title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The typed slug, or `None` when a create derives it from the title.
    #[must_use]
    pub fn slug(&self) -> Option<&str> {
        self.slug.as_deref()
    }

    /// The checked internal note, `None` (stored as NULL) for none.
    #[must_use]
    pub fn internal_note(&self) -> Option<&str> {
        self.internal_note.as_deref()
    }

    /// The checked SEO description, `None` (stored as NULL) for none.
    #[must_use]
    pub fn seo_description(&self) -> Option<&str> {
        self.seo_description.as_deref()
    }

    /// Whether the page is published after the save.
    #[must_use]
    pub const fn published(&self) -> bool {
        self.published
    }
}

/// The revision snapshot of a page (ADR 0011 §4), version 2: the properties
/// as stored after the save, in the order of the page form, and the body.
///
/// The body is rich text, named in [`RevisionSnapshot::RICH_TEXT_FIELDS`],
/// so the history does not send it as stored but as its display copy (ADR
/// 0011 §4, "Display"; editor.md §12.3), as for the posts. A revert gives
/// the form every field back but `published`, which the form keeps as it is
/// stored (ADR 0073, which extends ADR 0063 to the pages); the body goes
/// through the body editor's guards (editor.md §12.4).
///
/// Version 1 had no body; [`add_empty_content`] reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRevision {
    /// The page's title.
    pub title: String,
    /// The page's slug, as stored: typed, generated or imported.
    pub slug: String,
    /// The page's internal note, or `None` for none.
    pub internal_note: Option<String>,
    /// The page's SEO description, or `None` for none.
    pub seo_description: Option<String>,
    /// Whether the page is published; `false` for a hidden one.
    pub published: bool,
    /// The page's body as stored: the sanitiser's output, or the empty body,
    /// which the `NOT NULL` column holds for a page without one (ADR 0018
    /// §2.1). Never `None`, unlike a post's.
    pub content: String,
}

/// Upcasts version 1 of [`PageRevision`], which had no body, to version 2:
/// `content` is the empty body.
///
/// - `v1`: the members of the stored snapshot.
///
/// The empty body and not `null`, unlike a post's version 1 (`super::posts`):
/// the column is `NOT NULL` with the empty default, and no route wrote a
/// page's body before version 2, so it is what nearly every page held then
/// (the `content_normalize` task and a copy of a page whose body came in by
/// SQL are the exceptions; their version 1 lost the body, which no reading
/// can give back). With `null`, the first save of every page after version
/// 2 would also name `content` among its changed fields, because the stored
/// `""` differs from it, although the body did not change. A version 1
/// loaded into the form („Visszaállítás erre a változatra”) is therefore an
/// empty copy, which the body editor does not save over a stored body that
/// holds something until the editor ticks that it may (editor.md §12.4).
#[expect(
    clippy::unnecessary_wraps,
    reason = "an UpcastStep's apply returns a Result, and this step cannot fail"
)]
fn add_empty_content(mut v1: SnapshotObject) -> Result<SnapshotObject, UpcastStepError> {
    v1.insert(CONTENT_FIELD.to_owned(), Value::String(String::new()));
    Ok(v1)
}

impl RevisionSnapshot for PageRevision {
    const ENTITY_TYPE: &'static str = "pages";
    const SCHEMA_VERSION: i32 = 2;
    const FIELDS: &'static [&'static str] = &[
        TITLE_FIELD,
        SLUG_FIELD,
        INTERNAL_NOTE_FIELD,
        SEO_DESCRIPTION_FIELD,
        PUBLISHED_FIELD,
        CONTENT_FIELD,
    ];
    const RICH_TEXT_FIELDS: &'static [&'static str] = &[CONTENT_FIELD];
    const UPCASTS: &'static [UpcastStep] = &[UpcastStep {
        from: 1,
        apply: add_empty_content,
    }];
}

/// The member of a copy's `create` entry `details` that holds the id of the
/// page it was copied from: "a page Clone is a `create` with the source page
/// id in `details`" (ADR 0011 §5; ADR 0018 §2.4, "The activity log records
/// the source page"). The entry is the copy's, so it names the copy as its
/// record; the source is the one fact that the record itself does not hold.
pub const CLONE_SOURCE_KEY: &str = "source_id";

/// The `details` that a copy's `create` entry holds beside its own:
/// `{"source_id": <id>}`.
///
/// - `source_id`: the id of the page that was copied.
///
/// The id stays as it is when the source page is purged later: `details` is
/// a fact of the log, not a reference (ADR 0011 §5).
#[must_use]
pub fn clone_entry_details(source_id: i64) -> Map<String, Value> {
    Map::from_iter([(CLONE_SOURCE_KEY.to_owned(), Value::from(source_id))])
}

/// What the admin list of pages accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: the four columns the list shows (ADR 0018 §2.5, SHR-03),
///   text in the Hungarian alphabet (ADR 0020 §4), and `id`.
/// - Default order: the newest page first, by id, as backend1 listed them
///   (SHR-03).
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   title, the internal note and the slug (ADR 0020 §3, SHR-04);
///   `published`, the state, whose `false` lists the hidden pages;
///   `without_menu_item`, „Nincs menüpontja” (§2.5), the pages that no live
///   menu item links, whose column is the `page_id` of the live items that
///   the model left-joins as `menu_links` (`models::pages::MENU_LINKS_ALIAS`,
///   whose test holds the two together); and the trash filter, `trashed`
///   (ADR 0011 §8).
///
/// „Menüpont”, whether a live menu item links the page, is no sort field: it
/// is computed from the joined table, and the filter answers the one
/// question that the editors ask of it.
///
/// The field names are those of the page DTO
/// (`dtos::admin::pages::PageResponse`), because ra-core sorts on a record's
/// fields.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("title", "title"),
        SortKey::text("slug", "slug"),
        SortKey::plain("published", "published"),
        SortKey::plain("updated_at", "updated_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "id",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["title", "internal_note", "slug"]),
        FilterKey::flag("published", "published"),
        FilterKey::is_null("without_menu_item", "menu_links.page_id"),
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        activity::CHANGED_FIELDS_KEY,
        input::{FieldRule, NUL, char_count, trim},
        list_query::{Collation, FilterError, FilterValue, ListQueryError, OrderTerm, parse},
        revision::{
            REVERT_OF_KEY, Reason, check_snapshot_type, read_snapshot, save_entry_details,
            snapshot_object,
        },
    };

    /// `PageInput::check` with the slug, the note and the description left
    /// empty, and the page hidden.
    fn titled(title: &str) -> Result<PageInput, PageInputError> {
        PageInput::check(PageSave::Create, title, None, None, None, false)
    }

    /// The refusal of `rule` on `field`.
    fn refused(field: &'static str, rule: FieldRule) -> PageInputError {
        PageInputError::Field(FieldError::new(field, rule))
    }

    /// The text fields of a page save, as a refusal names them.
    const FIELDS_IN_FORM_ORDER: [&str; 4] = [
        TITLE_FIELD,
        SLUG_FIELD,
        INTERNAL_NOTE_FIELD,
        SEO_DESCRIPTION_FIELD,
    ];

    #[test]
    fn a_page_save_is_trimmed_and_otherwise_kept_as_written() {
        let input = PageInput::check(
            PageSave::Create,
            " \u{feff}Felvételi tájékoztató\n",
            Some("  felveteli-2026 "),
            Some("\tA régi oldal\n\nhelyett "),
            Some(" Minden a felvételiről. "),
            true,
        )
        .expect("a valid save");
        assert_eq!(input.title(), "Felvételi tájékoztató");
        assert_eq!(input.slug(), Some("felveteli-2026"));
        assert_eq!(input.internal_note(), Some("A régi oldal\n\nhelyett"));
        assert_eq!(input.seo_description(), Some("Minden a felvételiről."));
        assert!(input.published());
    }

    #[test]
    fn an_empty_slug_note_or_description_is_none() {
        for empty in [None, Some(""), Some(" \t\n"), Some("\u{a0}\u{feff}")] {
            let input = PageInput::check(PageSave::Create, "Menza", empty, empty, empty, false)
                .expect("valid");
            assert_eq!(
                (input.slug(), input.internal_note(), input.seo_description()),
                (None, None, None),
                "{empty:?}"
            );
            assert!(!input.published());
        }
    }

    #[test]
    fn an_edit_states_its_slug_and_stores_it_as_typed() {
        // ADR 0018 §2.3 makes a slug from the title only on create.
        for empty in [None, Some(""), Some(" \t\n"), Some("\u{a0}\u{feff}")] {
            assert_eq!(
                PageInput::check(PageSave::Edit, "Menza", empty, empty, empty, true),
                Err(refused(SLUG_FIELD, FieldRule::Required)),
                "{empty:?}"
            );
        }
        let input = PageInput::check(
            PageSave::Edit,
            " Menza ",
            Some(" ebed "),
            Some(""),
            None,
            true,
        )
        .expect("a valid edit");
        assert_eq!(
            (
                input.title(),
                input.slug(),
                input.internal_note(),
                input.seo_description(),
                input.published(),
            ),
            ("Menza", Some("ebed"), None, None, true)
        );
        // Every other rule of the slug holds for an edit as for a create.
        let too_long = format!("{}a", "a".repeat(SLUG_MAX_CHARS));
        for (slug, refusal) in [
            ("Ebéd", PageInputError::SlugInvalid),
            ("e\0bed", refused(SLUG_FIELD, FieldRule::InvalidCharacter)),
            (
                too_long.as_str(),
                refused(SLUG_FIELD, FieldRule::TooLong { max: 191 }),
            ),
        ] {
            assert_eq!(
                PageInput::check(PageSave::Edit, "Menza", Some(slug), None, None, false),
                Err(refusal),
                "{slug:?}"
            );
        }
    }

    #[test]
    fn an_edit_refuses_an_empty_slug_in_the_order_of_the_form() {
        let long = "x".repeat(400);
        assert_eq!(
            PageInput::check(PageSave::Edit, "M", None, Some(&long), None, true),
            Err(refused(TITLE_FIELD, FieldRule::TooShort { min: 2 }))
        );
        assert_eq!(
            PageInput::check(PageSave::Edit, "Menza", Some(" "), Some(&long), None, true),
            Err(refused(SLUG_FIELD, FieldRule::Required))
        );
    }

    #[test]
    fn a_title_has_two_to_255_characters_once_trimmed() {
        assert_eq!(
            titled(" Ős ").map(|input| input.title().to_owned()),
            Ok("Ős".to_owned())
        );
        let longest = "ő".repeat(TITLE_MAX_CHARS);
        assert_eq!(
            titled(&longest).map(|input| input.title().to_owned()),
            Ok(longest.clone())
        );
        let too_long = format!("{longest}ő");
        for (title, rule) in [
            ("", FieldRule::Required),
            ("  ", FieldRule::Required),
            ("Ő", FieldRule::TooShort { min: 2 }),
            (" a\n", FieldRule::TooShort { min: 2 }),
            ("Me\0nza", FieldRule::InvalidCharacter),
            (too_long.as_str(), FieldRule::TooLong { max: 255 }),
        ] {
            assert_eq!(titled(title), Err(refused(TITLE_FIELD, rule)), "{title:?}");
        }
    }

    #[test]
    fn a_typed_slug_is_lowercase_ascii_letters_digits_and_hyphens_up_to_191() {
        let longest = "a".repeat(SLUG_MAX_CHARS);
        for slug in ["menza", "2026", "-", "a--b", "-menza-", longest.as_str()] {
            let input = PageInput::check(PageSave::Create, "Menza", Some(slug), None, None, false);
            assert_eq!(
                input.map(|input| input.slug().map(str::to_owned)),
                Ok(Some(slug.to_owned()))
            );
        }
        for slug in [
            "Menza",
            "menza 2026",
            "étkezés",
            "menza_2026",
            "a/b",
            "a.b",
            "ｍ",
        ] {
            assert_eq!(
                PageInput::check(PageSave::Create, "Menza", Some(slug), None, None, false),
                Err(PageInputError::SlugInvalid),
                "{slug:?}"
            );
        }
        // The shared rules come first: a NUL and the length.
        assert_eq!(
            PageInput::check(
                PageSave::Create,
                "Menza",
                Some("men\0za"),
                None,
                None,
                false
            ),
            Err(refused(SLUG_FIELD, FieldRule::InvalidCharacter))
        );
        assert_eq!(
            PageInput::check(
                PageSave::Create,
                "Menza",
                Some(&format!("{longest}a")),
                None,
                None,
                false
            ),
            Err(refused(SLUG_FIELD, FieldRule::TooLong { max: 191 }))
        );
        assert_eq!(
            PageInput::check(
                PageSave::Create,
                "Menza",
                Some(&"A".repeat(192)),
                None,
                None,
                false
            ),
            Err(refused(SLUG_FIELD, FieldRule::TooLong { max: 191 }))
        );
    }

    #[test]
    fn the_note_and_the_description_have_their_limits() {
        let (note, description) = ("ű".repeat(255), "ű".repeat(300));
        let input = PageInput::check(
            PageSave::Create,
            "Menza",
            None,
            Some(&note),
            Some(&description),
            false,
        )
        .expect("at the limits");
        assert_eq!(input.internal_note(), Some(note.as_str()));
        assert_eq!(input.seo_description(), Some(description.as_str()));
        for (note, description, field, rule) in [
            (
                format!("{note}ű"),
                String::new(),
                INTERNAL_NOTE_FIELD,
                FieldRule::TooLong { max: 255 },
            ),
            (
                "a\0".to_owned(),
                String::new(),
                INTERNAL_NOTE_FIELD,
                FieldRule::InvalidCharacter,
            ),
            (
                String::new(),
                format!("{description}ű"),
                SEO_DESCRIPTION_FIELD,
                FieldRule::TooLong { max: 300 },
            ),
            (
                String::new(),
                "a\0".to_owned(),
                SEO_DESCRIPTION_FIELD,
                FieldRule::InvalidCharacter,
            ),
        ] {
            assert_eq!(
                PageInput::check(
                    PageSave::Create,
                    "Menza",
                    None,
                    Some(&note),
                    Some(&description),
                    false
                ),
                Err(refused(field, rule)),
                "{field}"
            );
        }
    }

    #[test]
    fn the_fields_are_checked_in_the_order_of_the_form() {
        let long = "x".repeat(400);
        assert_eq!(
            PageInput::check(
                PageSave::Create,
                "",
                Some("Rossz"),
                Some(&long),
                Some(&long),
                true
            ),
            Err(refused(TITLE_FIELD, FieldRule::Required))
        );
        assert_eq!(
            PageInput::check(
                PageSave::Create,
                "Menza",
                Some("Rossz"),
                Some(&long),
                Some(&long),
                true
            ),
            Err(PageInputError::SlugInvalid)
        );
        assert_eq!(
            PageInput::check(
                PageSave::Create,
                "Menza",
                None,
                Some(&long),
                Some(&long),
                true
            ),
            Err(refused(
                INTERNAL_NOTE_FIELD,
                FieldRule::TooLong { max: 255 }
            ))
        );
    }

    #[test]
    fn a_refused_slug_describes_what_it_takes() {
        assert_eq!(
            PageInputError::SlugInvalid.to_string(),
            "slug may hold only the lowercase letters a to z, the digits and hyphens"
        );
    }

    /// A revision with every field set.
    fn revision() -> PageRevision {
        PageRevision {
            title: "Felvételi".to_owned(),
            slug: "felveteli".to_owned(),
            internal_note: Some("Régi név".to_owned()),
            seo_description: None,
            published: true,
            content: "<p>Jelentkezés</p>".to_owned(),
        }
    }

    #[test]
    fn the_revision_snapshot_is_version_two_of_the_form_and_the_body() {
        check_snapshot_type::<PageRevision>().expect("a valid snapshot type");
        assert_eq!(PageRevision::ENTITY_TYPE, "pages");
        assert_eq!(PageRevision::SCHEMA_VERSION, 2);
        // The body is rich text: the history sends its display copy.
        assert_eq!(PageRevision::RICH_TEXT_FIELDS, [CONTENT_FIELD]);
        assert_eq!(PageRevision::FIELDS.last(), Some(&CONTENT_FIELD));
        // No value is a missing member.
        assert_eq!(
            Value::Object(snapshot_object(&revision()).expect("the allow-list")),
            json!({
                "title": "Felvételi",
                "slug": "felveteli",
                "internal_note": "Régi név",
                "seo_description": null,
                "published": true,
                "content": "<p>Jelentkezés</p>",
            })
        );
    }

    #[test]
    fn a_version_one_snapshot_reads_with_the_empty_body() {
        let v1 = json!({
            "title": "Felvételi",
            "slug": "felveteli",
            "internal_note": "Régi név",
            "seo_description": null,
            "published": true,
        });
        let Value::Object(members) = v1.clone() else {
            unreachable!("an object");
        };
        // The step adds only the body and leaves every other member alone.
        let mut expected = members.clone();
        expected.insert("content".to_owned(), json!(""));
        assert_eq!(add_empty_content(members), Ok(expected));
        assert_eq!(
            read_snapshot::<PageRevision>(1, v1),
            Ok(PageRevision {
                content: String::new(),
                ..revision()
            })
        );
        // A version 2 snapshot must hold its body: `null` is no page body.
        let mut no_body = snapshot_object(&revision()).expect("the allow-list");
        no_body.insert(CONTENT_FIELD.to_owned(), Value::Null);
        assert!(read_snapshot::<PageRevision>(2, Value::Object(no_body)).is_err());
    }

    #[test]
    fn a_copy_s_entry_names_its_source_page_by_id() {
        assert_eq!(
            Value::Object(clone_entry_details(8)),
            json!({"source_id": 8})
        );
        // Beside the keys that a save's own details take, never instead of
        // one: `revisions::record_save` refuses those as extra details.
        assert!(![CHANGED_FIELDS_KEY, REVERT_OF_KEY].contains(&CLONE_SOURCE_KEY));
    }

    #[test]
    fn the_page_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn pages_are_listed_by_id_the_newest_first() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [OrderTerm {
                column: "id",
                collation: Collation::Default,
                direction: Direction::Desc,
            }]
        );
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("title", Collation::Hungarian),
            ("slug", Collation::Hungarian),
            ("published", Collation::Default),
            ("updated_at", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}"))).expect(field);
            assert_eq!(
                (query.sort.column, query.sort.collation),
                (field, collation)
            );
        }
        for field in ["content", "internal_note", "created_at", "Title"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_filters_are_the_ids_the_search_box_the_state_the_menu_item_and_the_trash() {
        let searched = parse(&LIST, Some("q=menza")).expect("the search box");
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["title", "internal_note", "slug"]
        );
        let hidden = parse(&LIST, Some("published=false")).expect("the state filter");
        assert_eq!(hidden.filters.len(), 1);
        assert_eq!(hidden.filters[0].key.kind.columns(), ["published"]);
        assert_eq!(hidden.filters[0].value, FilterValue::Flag(false));
        assert_eq!(
            parse(&LIST, Some("published=hidden")),
            Err(ListQueryError::Filter("published", FilterError::Flag))
        );
        // „Nincs menüpontja” (ADR 0018 §2.5): only `true`, since a list
        // without the filter shows the pages of both kinds.
        let unlinked = parse(&LIST, Some("without_menu_item=true")).expect("„Nincs menüpontja”");
        assert_eq!(unlinked.filters.len(), 1);
        assert_eq!(
            unlinked.filters[0].key.kind.columns(),
            ["menu_links.page_id"]
        );
        assert_eq!(unlinked.filters[0].value, FilterValue::IsNull);
        for value in ["false", "1", ""] {
            assert_eq!(
                parse(&LIST, Some(&format!("without_menu_item={value}"))),
                Err(ListQueryError::Filter(
                    "without_menu_item",
                    FilterError::True
                )),
                "{value}"
            );
        }
        // The trash filter (ADR 0011 §8), with the others beside it.
        assert!(!unlinked.in_trash() && !hidden.in_trash());
        let trashed = parse(&LIST, Some("trashed=true&q=menza&without_menu_item=true"))
            .expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.filters.len(), 3);
        for param in ["hidden", "slug", "deleted", "has_menu_item"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=true"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn a_checked_page_save_holds_only_storable_values(
            title in any::<String>(),
            slug in proptest::option::of(prop_oneof![any::<String>(), " ?[a-z0-9-]{0,200} ?"]),
            internal_note in proptest::option::of(any::<String>()),
            seo_description in proptest::option::of(any::<String>()),
            published in any::<bool>(),
            save in prop_oneof![Just(PageSave::Create), Just(PageSave::Edit)],
        ) {
            match PageInput::check(
                save,
                &title,
                slug.as_deref(),
                internal_note.as_deref(),
                seo_description.as_deref(),
                published,
            ) {
                Ok(input) => {
                    prop_assert_eq!(input.title(), trim(&title));
                    let title_chars = char_count(input.title());
                    prop_assert!((TITLE_MIN_CHARS..=TITLE_MAX_CHARS).contains(&title_chars));
                    prop_assert!(!input.title().contains(NUL));
                    // What the `pages` table takes, as the editor typed it;
                    // none only for the slug of a create left empty.
                    if let Some(stored) = input.slug() {
                        prop_assert!(slug::is_slug(stored));
                        prop_assert!(stored.len() <= SLUG_MAX_CHARS);
                        prop_assert_eq!(Some(stored), slug.as_deref().map(trim));
                    } else {
                        let empty = slug.as_deref().is_none_or(|slug| trim(slug).is_empty());
                        prop_assert!(empty);
                        prop_assert_eq!(save, PageSave::Create);
                    }
                    for (text, max) in [
                        (input.internal_note(), INTERNAL_NOTE_MAX_CHARS),
                        (input.seo_description(), SEO_DESCRIPTION_MAX_CHARS),
                    ] {
                        let storable = text.is_none_or(|text| {
                            !text.is_empty() && !text.contains(NUL) && char_count(text) <= max
                        });
                        prop_assert!(storable);
                    }
                    prop_assert_eq!(input.published(), published);
                }
                // A slug that the shared rules take is refused for its form
                // only when it holds another character.
                Err(PageInputError::SlugInvalid) => {
                    let typed = slug.as_deref().map(trim).unwrap_or_default();
                    prop_assert!(!typed.is_empty() && !slug::is_slug(typed));
                }
                Err(PageInputError::Field(error)) => {
                    prop_assert!(FIELDS_IN_FORM_ORDER.contains(&error.field));
                }
            }
        }

        #[test]
        fn a_create_and_an_edit_differ_only_on_an_empty_slug(
            title in prop_oneof![any::<String>(), "[A-Za-zÁÉŐőű ]{0,12}"],
            slug in proptest::option::of(prop_oneof![any::<String>(), " ?[a-z0-9-]{0,4} ?", "[ \t]{0,2}"]),
            internal_note in proptest::option::of(prop_oneof![any::<String>(), ".{250,260}"]),
            published in any::<bool>(),
        ) {
            let check = |save| {
                PageInput::check(
                    save,
                    &title,
                    slug.as_deref(),
                    internal_note.as_deref(),
                    None,
                    published,
                )
            };
            let (create, edit) = (check(PageSave::Create), check(PageSave::Edit));
            let empty = slug.as_deref().is_none_or(|slug| trim(slug).is_empty());
            match (&create, empty) {
                (_, false) => prop_assert_eq!(&edit, &create),
                // A refused title comes first in both.
                (Err(PageInputError::Field(error)), true) if error.field == TITLE_FIELD => {
                    prop_assert_eq!(&edit, &create);
                }
                // Otherwise the edit stops at the slug, before the note.
                (_, true) => {
                    prop_assert_eq!(&edit, &Err(refused(SLUG_FIELD, FieldRule::Required)));
                }
            }
        }

        #[test]
        fn a_revision_of_any_page_reads_back_as_itself(
            title in any::<String>(),
            slug in "[a-z0-9-]{1,191}",
            internal_note in any::<Option<String>>(),
            seo_description in any::<Option<String>>(),
            published in any::<bool>(),
            content in any::<String>(),
        ) {
            let revision = PageRevision {
                title,
                slug,
                internal_note,
                seo_description,
                published,
                content,
            };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<PageRevision>(
                    PageRevision::SCHEMA_VERSION,
                    Value::Object(stored.clone()),
                ),
                Ok(revision.clone())
            );
            // The same page stored as version 1, without its body, reads back
            // with the empty body and every other field as it was.
            let mut v1 = stored;
            v1.remove(CONTENT_FIELD);
            prop_assert_eq!(
                read_snapshot::<PageRevision>(1, Value::Object(v1)),
                Ok(PageRevision { content: String::new(), ..revision })
            );
        }

        #[test]
        fn a_copy_s_entry_holds_exactly_its_source_id(source_id in any::<i64>()) {
            let details = clone_entry_details(source_id);
            prop_assert_eq!(details.len(), 1);
            prop_assert_eq!(details[CLONE_SOURCE_KEY].as_i64(), Some(source_id));
            // What `save_entry_details` adds to a create entry: these alone.
            let saved = save_entry_details(
                Reason::Create,
                None,
                None,
                &Map::new(),
                Some(details.clone()),
            );
            prop_assert_eq!(saved, Ok(Some(details)));
        }

        #[test]
        fn every_sort_of_the_page_list_ends_on_the_id(
            key in proptest::sample::select(LIST.sort_keys.to_vec()),
            direction in proptest::sample::select(Direction::ALL.to_vec()),
        ) {
            let query = parse(&LIST, Some(&format!("sort={}&order={direction}", key.field)))
                .expect("accepted");
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }
    }
}
