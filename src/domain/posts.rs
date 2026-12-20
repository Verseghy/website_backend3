//! The pure rules of posts, „bejegyzések” (parity POS-L01 to POS-L03,
//! POS-F01, POS-H14; ADR 0009, ADR 0011 §4, ADR 0018 §1, ADR 0020).
//!
//! - The list contract of `GET /api/admin/posts` ([`LIST`]): the fields a
//!   list of posts may be sorted on and the filters it takes.
//! - The properties of a post save ([`PostInput::check`]): the title, the
//!   short description, the date, the labels, the author, the colour and the
//!   two flags ([`PostFlags`]), checked with the shared input rules of
//!   `super::input`. The date is required on every save, also of a draft (ADR
//!   0018 §1.3). The limits are the legacy ones. Whether the labels and the
//!   author are live ones only the database knows: `models::posts` checks it
//!   (POS-H11), and with it what a published post must have
//!   ([`PublishError`]).
//! - The index image, which every post has from its create on: a save may
//!   replace it and never clear it (POS-H13,
//!   [`PostInputError::IndexImageRequired`]).
//! - The gallery, an ordered list of files ([`GALLERY_OWNER`], POS-F02).
//! - The revision snapshot of a post ([`PostRevision`], version 1), which
//!   every create and update writes (ADR 0011 §4).
//!
//! The body is not checked here: an edit stores it only through the content
//! write service (`crate::models::content`), with its search text, policy and
//! integrity tag. Who may publish or feature a post and edit a published one
//! is a record rule of `super::authz` (`check_post_save`).

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    input::{self, FieldError},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    media_rules::EntityImageFolder,
    owned_files::FileOwner,
    revision::{Reference, RevisionSnapshot, SnapshotObject, UpcastStep, UpcastStepError},
};

/// The title field of a post save, as the request DTO spells it
/// (`dtos::admin::posts::PostRequest`), and the column it is stored in.
pub const TITLE_FIELD: &str = "title";

/// The description field of a post save, as the request DTO spells it, and
/// the column it is stored in.
pub const DESCRIPTION_FIELD: &str = "description";

/// The date field of a post save, as the request DTO spells it, and the
/// column it is stored in.
pub const DATE_FIELD: &str = "date";

/// The labels field of a post save, as the request DTO and the revision
/// snapshot spell it: the ids of the post's labels.
pub const LABEL_IDS_FIELD: &str = "label_ids";

/// The author field of a post save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const AUTHOR_ID_FIELD: &str = "author_id";

/// The colour field of a post save, as the request DTO spells it, and the
/// column it is stored in.
pub const COLOR_FIELD: &str = "color";

/// The index image of a post save, as the edit's request DTO
/// (`dtos::admin::posts::PostEditRequest`) and the revision snapshot spell it,
/// and the column it is stored in.
pub const INDEX_IMAGE_FIELD: &str = "index_image";

/// The index image's line of the file-owner registry
/// (`super::owned_files::FILE_OWNERS`): the column holds `index/<name>`, a file
/// in `posts_images/index/`.
pub const INDEX_IMAGE_OWNER: FileOwner = FileOwner {
    entity: PostRevision::ENTITY_TYPE,
    column: INDEX_IMAGE_FIELD,
    folder: EntityImageFolder::PostIndexImages,
};

/// The gallery of a post save, as the edit's request DTO
/// (`dtos::admin::posts::PostEditRequest`) and the revision snapshot spell it,
/// and the column it is stored in.
pub const IMAGES_FIELD: &str = "images";

/// The gallery's line of the file-owner registry
/// (`super::owned_files::FILE_OWNERS`): the column holds a JSON array of
/// `<name>`, each a file in `posts_images/`. An upload takes images only (ADR
/// 0015 §6), but an imported gallery may hold other files, which stay
/// (POS-F02).
pub const GALLERY_OWNER: FileOwner = FileOwner {
    entity: PostRevision::ENTITY_TYPE,
    column: IMAGES_FIELD,
    folder: EntityImageFolder::PostImages,
};

/// The featured flag of a post save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const FEATURED_FIELD: &str = "featured";

/// The published flag of a post save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const PUBLISHED_FIELD: &str = "published";

/// The body of a post, as the update DTO and the revision snapshot spell it,
/// and the column it is stored in: rich text, which only the content write
/// service writes (`models::content`, ADR 0013 §5).
pub const CONTENT_FIELD: &str = "content";

/// The most characters a post's title has, once trimmed: the limit of the
/// old admin (parity POS-F01; ADR 0009, "Column types": the length limit
/// lives in domain validation, not in the schema).
pub const TITLE_MAX_CHARS: usize = 255;

/// The most characters a post's description has, once trimmed: the limit of
/// the old admin (parity POS-F01).
pub const DESCRIPTION_MAX_CHARS: usize = 1024;

/// Why a post save was refused before the database was asked: by
/// [`PostInput::check`], or for its missing index image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PostInputError {
    /// A field broke one of the rules that every resource shares.
    #[error(transparent)]
    Field(#[from] FieldError),
    /// The post has no date. A code of its own (`post.date_required`) and not
    /// the shared "required", because ADR 0018 §1.3 names it: backend1 took a
    /// post without one.
    #[error("{DATE_FIELD} is required: every save of a post sets its date")]
    DateRequired,
    /// A create without an image, or an edit that would leave the post without
    /// one, a draft too (POS-H13; ADR 0009, "Post index image"). A code of its
    /// own (`post.index_image_required`), as the date has.
    #[error("{INDEX_IMAGE_FIELD} is required: a post's image can be replaced, never cleared")]
    IndexImageRequired,
}

/// What a post lacks to be published. The table's CHECKs ask for the same, so
/// the database never has to refuse such a save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PublishError {
    /// The post has no author, or one that does not exist or is in the trash
    /// (ADR 0018 §1.3).
    #[error(
        "{AUTHOR_ID_FIELD} must name an author that is not in the trash: the post is published"
    )]
    AuthorRequired,
}

impl PublishError {
    /// The field that the editor has to fill in.
    #[must_use]
    pub const fn field(self) -> &'static str {
        match self {
            Self::AuthorRequired => AUTHOR_ID_FIELD,
        }
    }
}

/// The two flags of a post that only an account with `publish posts` may
/// change (ADR 0018 §1.2; `super::authz::check_post_save`). The default is a
/// new draft's: neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct PostFlags {
    /// Whether the public site features the post.
    pub featured: bool,
    /// Whether the post is published; a post that is not is a draft.
    pub published: bool,
}

/// The properties of a post save, checked and trimmed: what a create or an
/// update writes, and nothing else (parity SHR-10).
///
/// The only way to build one is [`PostInput::check`], so a value that reaches
/// the model has passed every rule; its fields are private for that reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PostInput {
    /// The trimmed title, 1 to [`TITLE_MAX_CHARS`] characters, without
    /// U+0000.
    title: String,
    /// The trimmed description, 1 to [`DESCRIPTION_MAX_CHARS`] characters,
    /// without U+0000; `None` for no description, never `Some("")`.
    description: Option<String>,
    /// The Europe/Budapest midnight of the post's day.
    midnight: DateTime<Utc>,
    /// The ids of the post's labels, each once; empty for none.
    label_ids: BTreeSet<i64>,
    /// The id of the post's author; `None` for a draft without one.
    author_id: Option<i64>,
    /// The trimmed colour, `#rrggbb`.
    color: String,
    /// Whether the post is featured and published after the save.
    flags: PostFlags,
}

impl PostInput {
    /// Checks the properties of a post save, in the order the post form shows
    /// them, and returns the values to store.
    ///
    /// - `title`: the title as the request sent it.
    /// - `description`: the short description as the request sent it; `None`
    ///   when it sent `null` or left the member out.
    /// - `date`: the post's calendar day; `None` when the request sent `null`
    ///   or left the member out. Nothing is filled in here: the form shows
    ///   today's date before the save, and the editor sees what is stored.
    /// - `label_ids`: the ids of all the labels the post has after the save,
    ///   in any order. An id that is there twice counts once.
    /// - `author_id`: the id of the post's author; `None` for none.
    /// - `color`: the colour as the request sent it.
    /// - `flags`: whether the post is featured and published after the save.
    ///
    /// The texts are trimmed, and the description keeps its line breaks. A
    /// description that is empty once trimmed is none (SHR-09). The ids have
    /// no rule of their own here: the model refuses one that names no live
    /// record, whatever number it is. Nor have the flags: the caller asks
    /// `super::authz::check_post_save` first, and only then may the model
    /// answer what a published post lacks ([`PublishError`]).
    ///
    /// # Errors
    ///
    /// The [`PostInputError`] of the first field that breaks a rule: the
    /// title (`super::input::required_text`, [`TITLE_MAX_CHARS`]), the
    /// description (`super::input::optional_text`,
    /// [`DESCRIPTION_MAX_CHARS`]), the date
    /// ([`PostInputError::DateRequired`], `super::input::stored_day`), then
    /// the colour (`super::input::color`).
    pub fn check(
        title: &str,
        description: Option<&str>,
        date: Option<NaiveDate>,
        label_ids: impl IntoIterator<Item = i64>,
        author_id: Option<i64>,
        color: &str,
        flags: PostFlags,
    ) -> Result<Self, PostInputError> {
        Ok(Self {
            title: input::required_text(TITLE_FIELD, title, TITLE_MAX_CHARS)?,
            description: input::optional_text(
                DESCRIPTION_FIELD,
                description,
                DESCRIPTION_MAX_CHARS,
            )?,
            midnight: input::stored_day(DATE_FIELD, date.ok_or(PostInputError::DateRequired)?)?,
            label_ids: label_ids.into_iter().collect(),
            author_id,
            color: input::color(COLOR_FIELD, color)?,
            flags,
        })
    }

    /// The checked title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The checked description, `None` (stored as NULL) for none.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// The post's day as `posts.date` stores it: its Europe/Budapest midnight
    /// (ADR 0010 point 2).
    #[must_use]
    pub const fn midnight(&self) -> DateTime<Utc> {
        self.midnight
    }

    /// The ids of the post's labels, each once, ascending.
    #[must_use]
    pub const fn label_ids(&self) -> &BTreeSet<i64> {
        &self.label_ids
    }

    /// The id of the post's author, `None` (stored as NULL) for none.
    #[must_use]
    pub const fn author_id(&self) -> Option<i64> {
        self.author_id
    }

    /// The checked colour.
    #[must_use]
    pub fn color(&self) -> &str {
        &self.color
    }

    /// Whether the post is featured and published after the save.
    #[must_use]
    pub const fn flags(&self) -> PostFlags {
        self.flags
    }
}

/// The revision snapshot of a post (ADR 0011 §4), version 2: the fields as
/// stored after the save, in the order of the post form, and the body.
///
/// A purge finds the files of a post's earlier images only in its revisions
/// (ADR 0011 §6, `super::owned_files::FILE_OWNERS`). The body is rich text,
/// named in [`RevisionSnapshot::RICH_TEXT_FIELDS`], so the history does not
/// send it as stored but as its display copy (ADR 0011 §4, "Display";
/// editor.md §12.3). The preview token is never in
/// it: whoever holds it reads the draft without signing in (ADR 0018 §1.5).
///
/// Version 1 had no body; [`add_empty_content`] reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostRevision {
    /// The post's title.
    pub title: String,
    /// The post's short description, or `None` for none.
    pub description: Option<String>,
    /// The post's calendar day, `YYYY-MM-DD`, or `None` for an imported draft
    /// without one. The day and not the stored instant: it is what a revert
    /// gives back to the form, and new tz data cannot move it.
    pub date: Option<NaiveDate>,
    /// The ids of the post's labels, ascending, those of trashed labels
    /// included (`models::post_labels`).
    pub label_ids: Vec<i64>,
    /// The id of the post's author, or `None` for a draft without one.
    pub author_id: Option<i64>,
    /// The post's colour, `#rrggbb`.
    pub color: String,
    /// The post's index image as the column stores it, or `None` for a draft
    /// that came without one.
    pub index_image: Option<String>,
    /// The post's gallery as the column stores it, a JSON array. Kept as the
    /// stored JSON, so a save of the properties never depends on its items.
    pub images: Value,
    /// Whether the public site features the post.
    pub featured: bool,
    /// Whether the post is published.
    pub published: bool,
    /// The post's body as stored, the sanitiser's output, or `None` for a
    /// post whose body was never written.
    pub content: Option<String>,
}

/// Upcasts version 1 of [`PostRevision`], which had no body, to version 2:
/// `content` is `null`. Every post saved before version 2 had none, because
/// nothing wrote a body before the content write service, which came with
/// version 2.
///
/// - `v1`: the members of the stored snapshot.
#[expect(
    clippy::unnecessary_wraps,
    reason = "an UpcastStep's apply returns a Result, and this step cannot fail"
)]
fn add_empty_content(mut v1: SnapshotObject) -> Result<SnapshotObject, UpcastStepError> {
    v1.insert(CONTENT_FIELD.to_owned(), Value::Null);
    Ok(v1)
}

impl RevisionSnapshot for PostRevision {
    const ENTITY_TYPE: &'static str = "posts";
    const SCHEMA_VERSION: i32 = 2;
    const FIELDS: &'static [&'static str] = &[
        TITLE_FIELD,
        DESCRIPTION_FIELD,
        DATE_FIELD,
        LABEL_IDS_FIELD,
        AUTHOR_ID_FIELD,
        COLOR_FIELD,
        INDEX_IMAGE_FIELD,
        IMAGES_FIELD,
        FEATURED_FIELD,
        PUBLISHED_FIELD,
        CONTENT_FIELD,
    ];
    const RICH_TEXT_FIELDS: &'static [&'static str] = &[CONTENT_FIELD];
    const UPCASTS: &'static [UpcastStep] = &[UpcastStep {
        from: 1,
        apply: add_empty_content,
    }];
    const REFERENCES: &'static [Reference] = &[
        Reference {
            field: LABEL_IDS_FIELD,
            table: "labels",
        },
        Reference {
            field: AUTHOR_ID_FIELD,
            table: "authors",
        },
    ];
}

/// What the admin list of posts accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: the seven columns the list shows (POS-L01, SHR-03), text in
///   the Hungarian alphabet (ADR 0020 §4), and `id`, which ra-core sorts on
///   when a screen sets no sort of its own. Drafts without an author or an
///   image come last in an ascending sort on it, PostgreSQL's order for NULL.
///   A sort on the image goes by its stored file name, which is random, so
///   its use is to bring the drafts without one together.
/// - Default order: the latest date first, then the highest id (POS-L03,
///   SHR-03). A draft without a date counts as older than every dated post,
///   as in backend1, whose MySQL sorted NULL so: such drafts end the list
///   instead of heading it.
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   title and the author's name (POS-L01, SHR-04); `published`, whose
///   `false` is the „Piszkozat” filter (POS-L02); and `trashed`, „Lomtár”,
///   the posts in the trash instead of the live ones (ADR 0011 §8).
///
/// The field names are those of the post DTO
/// (`dtos::admin::posts::PostResponse`), because ra-core sorts on a record's
/// fields. The author's name is a column of `authors`, which
/// `models::posts` joins.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("title", "title"),
        SortKey::text("color", "color"),
        SortKey::text("index_image", "index_image"),
        SortKey::text("author_name", "authors.name"),
        SortKey::plain("featured", "featured"),
        SortKey::null_smallest("date", "date"),
        SortKey::plain("published", "published"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "date",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["title", "authors.name"]),
        FilterKey::flag("published", "published"),
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::domain::{
        budapest::midnight_to_date,
        input::{FieldRule, char_count, trim},
        list_query::{
            Collation, FilterError, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse,
        },
        owned_files::{FILE_OWNERS, snapshot_owners},
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    #[test]
    fn the_post_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn posts_are_listed_by_date_then_by_id_both_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "date",
                    collation: Collation::NullSmallest,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, column, collation) in [
            ("title", "title", Collation::Hungarian),
            ("color", "color", Collation::Hungarian),
            ("index_image", "index_image", Collation::Hungarian),
            ("author_name", "authors.name", Collation::Hungarian),
            ("featured", "featured", Collation::Default),
            ("date", "date", Collation::NullSmallest),
            ("published", "published", Collation::Default),
            ("id", "id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}"))).expect(field);
            assert_eq!(
                (query.sort.column, query.sort.collation),
                (column, collation)
            );
        }
        for field in ["content", "preview_token", "authors.name", "Title"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_filters_are_the_ids_the_search_box_the_state_and_the_trash() {
        let searched = parse(&LIST, Some("q=szakkor")).expect("the search box");
        assert!(!searched.in_trash());
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["title", "authors.name"]
        );
        let drafts = parse(&LIST, Some("published=false")).expect("the draft filter");
        assert_eq!(drafts.filters.len(), 1);
        assert_eq!(drafts.filters[0].key.kind.columns(), ["published"]);
        assert_eq!(drafts.filters[0].value, FilterValue::Flag(false));
        assert_eq!(
            parse(&LIST, Some("published=draft")),
            Err(ListQueryError::Filter("published", FilterError::Flag))
        );
        // The trash filter (ADR 0011 §8) takes the other filters along: the
        // drafts in the trash, searched.
        let trashed =
            parse(&LIST, Some("trashed=true&published=false&q=szakkor")).expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.filters.len(), 3);
        for param in ["draft", "title", "deleted"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=true"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn every_sort_of_the_post_list_ends_on_the_id(
            key in proptest::sample::select(LIST.sort_keys.to_vec()),
            direction in proptest::sample::select(Direction::ALL.to_vec()),
        ) {
            let query = parse(&LIST, Some(&format!("sort={}&order={direction}", key.field)))
                .expect("accepted");
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }
    }

    /// A valid colour.
    const COLOR: &str = "#1E88E5";

    /// The day `text`, `YYYY-MM-DD`.
    fn day(text: &str) -> NaiveDate {
        text.parse()
            .unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    /// A valid day.
    fn valid_day() -> NaiveDate {
        day("2026-10-24")
    }

    /// [`PostInput::check`] of a post without labels and author, which have no
    /// rule of their own here.
    fn check(
        title: &str,
        description: Option<&str>,
        date: Option<NaiveDate>,
        color: &str,
    ) -> Result<PostInput, PostInputError> {
        let flags = PostFlags::default();
        PostInput::check(title, description, date, [], None, color, flags)
    }

    /// The refusal of `field` for `rule`.
    fn refused(field: &'static str, rule: FieldRule) -> Result<PostInput, PostInputError> {
        Err(PostInputError::Field(FieldError::new(field, rule)))
    }

    #[test]
    fn a_post_is_stored_trimmed_with_its_budapest_midnight() {
        let input = check(
            "\u{feff} Őszi  hír \n",
            Some("\tElső sor\n\nMásodik "),
            Some(valid_day()),
            " #1e88E5 ",
        )
        .expect("valid");
        assert_eq!(input.title(), "Őszi  hír");
        assert_eq!(input.description(), Some("Első sor\n\nMásodik"));
        assert_eq!(
            input.midnight(),
            "2026-10-23T22:00:00Z"
                .parse::<DateTime<Utc>>()
                .expect("an instant")
        );
        assert_eq!(input.color(), "#1e88E5");
        assert_eq!(input.label_ids(), &BTreeSet::new());
        assert_eq!(input.author_id(), None);
    }

    #[test]
    fn a_post_has_each_label_once_whatever_the_order() {
        // An id that no record can have passes too: the model refuses it.
        let input = PostInput::check(
            "Hír",
            None,
            Some(valid_day()),
            [5, 2, 5, -1, 2],
            Some(0),
            COLOR,
            PostFlags::default(),
        )
        .expect("valid");
        assert_eq!(input.label_ids(), &BTreeSet::from([-1, 2, 5]));
        assert_eq!(input.author_id(), Some(0));
    }

    #[test]
    fn a_published_post_needs_an_author_and_every_post_an_index_image() {
        let error = PublishError::AuthorRequired;
        assert_eq!(error.field(), "author_id");
        assert_eq!(
            error.to_string(),
            "author_id must name an author that is not in the trash: the post is published"
        );
        assert_eq!(
            PostInputError::IndexImageRequired.to_string(),
            "index_image is required: a post's image can be replaced, never cleared"
        );
        // The check itself asks for no author: the writer lock comes first.
        let flags = PostFlags {
            featured: false,
            published: true,
        };
        let input = PostInput::check("Hír", None, Some(valid_day()), [], None, COLOR, flags);
        assert_eq!(input.expect("valid").flags(), flags);
        assert_eq!(
            PostFlags::default(),
            PostFlags {
                featured: false,
                published: false,
            }
        );
    }

    #[test]
    fn an_empty_description_is_none() {
        for empty in [None, Some(""), Some(" \r\n\t"), Some("\u{a0}\u{feff}")] {
            let input = check("Hír", empty, Some(valid_day()), COLOR).expect("valid");
            assert_eq!(input.description(), None, "{empty:?}");
        }
    }

    #[test]
    fn the_title_takes_1_to_255_characters_and_the_description_up_to_1024() {
        // Two bytes each: the limits count characters.
        let (title, description) = ("Ő".repeat(255), "ű".repeat(1024));
        let longest = check(&title, Some(&description), Some(valid_day()), COLOR).expect("valid");
        assert_eq!(longest.title(), title);
        assert_eq!(longest.description(), Some(description.as_str()));
        assert_eq!(
            check(&format!("{title}x"), None, Some(valid_day()), COLOR),
            refused(TITLE_FIELD, FieldRule::TooLong { max: 255 })
        );
        assert_eq!(
            check(
                "x",
                Some(&format!("{description}x")),
                Some(valid_day()),
                COLOR
            ),
            refused(DESCRIPTION_FIELD, FieldRule::TooLong { max: 1024 })
        );
        for empty in ["", " \n", "\u{feff}"] {
            assert_eq!(
                check(empty, None, Some(valid_day()), COLOR),
                refused(TITLE_FIELD, FieldRule::Required),
                "{empty:?}"
            );
        }
    }

    #[test]
    fn a_post_without_a_date_or_with_a_day_that_cannot_be_stored_is_refused() {
        assert_eq!(
            check("Hír", None, None, COLOR),
            Err(PostInputError::DateRequired)
        );
        assert_eq!(
            PostInputError::DateRequired.to_string(),
            "date is required: every save of a post sets its date"
        );
        assert_eq!(
            check("Hír", None, Some(day("2100-07-01")), COLOR),
            refused(DATE_FIELD, FieldRule::InvalidDay { max_year: 2099 })
        );
    }

    #[test]
    fn the_colour_is_required_and_has_the_form_of_every_colour() {
        for (color, rule) in [
            ("", FieldRule::Required),
            (" ", FieldRule::Required),
            ("1E88E5", FieldRule::InvalidColor),
            ("kék", FieldRule::InvalidColor),
        ] {
            assert_eq!(
                check("Hír", None, Some(valid_day()), color),
                refused(COLOR_FIELD, rule),
                "{color:?}"
            );
        }
    }

    #[test]
    fn the_first_refused_field_is_named_in_the_order_of_the_form() {
        let nul = || Some("a\0");
        for (outcome, expected) in [
            (
                check("", nul(), None, ""),
                refused(TITLE_FIELD, FieldRule::Required),
            ),
            (
                check("Hír", nul(), None, ""),
                refused(DESCRIPTION_FIELD, FieldRule::InvalidCharacter),
            ),
            (
                check("Hír", None, None, ""),
                Err(PostInputError::DateRequired),
            ),
            (
                check("Hír", None, Some(valid_day()), ""),
                refused(COLOR_FIELD, FieldRule::Required),
            ),
        ] {
            assert_eq!(outcome, expected);
        }
    }

    /// A revision with every field set.
    fn revision() -> PostRevision {
        PostRevision {
            title: "Őszi hír".to_owned(),
            description: None,
            date: Some(valid_day()),
            label_ids: vec![2, 5],
            author_id: Some(7),
            color: COLOR.to_owned(),
            index_image: Some("index/0f1e.jpg".to_owned()),
            images: json!(["2a3b.jpg"]),
            featured: false,
            published: true,
            content: Some("<p>Szöveg</p>".to_owned()),
        }
    }

    #[test]
    fn the_revision_snapshot_is_version_two_of_the_form_and_the_body_without_token() {
        check_snapshot_type::<PostRevision>().expect("a valid snapshot type");
        assert_eq!(PostRevision::ENTITY_TYPE, "posts");
        assert_eq!(PostRevision::SCHEMA_VERSION, 2);
        // The body is rich text, which the history sends only as its display
        // copy (editor.md §12.4), never as stored.
        assert_eq!(PostRevision::RICH_TEXT_FIELDS, ["content"]);
        // No value is `null`, never a missing member; the date is the day.
        assert_eq!(
            Value::Object(snapshot_object(&revision()).expect("the allow-list")),
            json!({
                "title": "Őszi hír",
                "description": null,
                "date": "2026-10-24",
                "label_ids": [2, 5],
                "author_id": 7,
                "color": COLOR,
                "index_image": "index/0f1e.jpg",
                "images": ["2a3b.jpg"],
                "featured": false,
                "published": true,
                "content": "<p>Szöveg</p>",
            })
        );
    }

    #[test]
    fn version_one_reads_as_a_post_without_a_body() {
        let v1 = json!({
            "title": "Őszi hír",
            "description": null,
            "date": "2026-10-24",
            "label_ids": [2, 5],
            "author_id": 7,
            "color": COLOR,
            "index_image": "index/0f1e.jpg",
            "images": ["2a3b.jpg"],
            "featured": false,
            "published": true,
        });
        let Value::Object(members) = v1.clone() else {
            unreachable!("an object");
        };
        // The step adds only the body and leaves every other member alone.
        let mut expected = members.clone();
        expected.insert("content".to_owned(), Value::Null);
        assert_eq!(add_empty_content(members), Ok(expected));
        assert_eq!(
            read_snapshot::<PostRevision>(1, v1),
            Ok(PostRevision {
                content: None,
                ..revision()
            })
        );
    }

    #[test]
    fn the_snapshot_holds_every_owned_file_column_of_the_posts() {
        // A purge reads the files of earlier images from the revisions
        // (ADR 0011 §6), and refuses a snapshot type without the columns.
        let owners = snapshot_owners(FILE_OWNERS, PostRevision::ENTITY_TYPE, PostRevision::FIELDS)
            .expect("every column");
        assert_eq!(
            owners.iter().map(|owner| owner.column).collect::<Vec<_>>(),
            ["index_image", "images"]
        );
    }

    proptest! {
        #[test]
        fn an_accepted_post_is_trimmed_and_within_every_limit(
            title in any::<String>(),
            description in any::<Option<String>>(),
            days in 0_i32..1_000_000,
            label_ids in any::<Vec<i64>>(),
            author_id in any::<Option<i64>>(),
            color in "( )?#[0-9a-fA-F]{5,7}",
            (featured, published) in any::<(bool, bool)>(),
        ) {
            let flags = PostFlags { featured, published };
            let date = NaiveDate::from_num_days_from_ce_opt(days).expect("a day");
            if let Ok(input) = PostInput::check(
                &title,
                description.as_deref(),
                Some(date),
                label_ids.iter().copied(),
                author_id,
                &color,
                flags,
            ) {
                prop_assert_eq!(input.title(), trim(&title));
                prop_assert!((1..=TITLE_MAX_CHARS).contains(&char_count(input.title())));
                let expected = description.as_deref().map(trim).filter(|text| !text.is_empty());
                prop_assert_eq!(input.description(), expected);
                prop_assert_eq!(input.color(), trim(&color));
                prop_assert_eq!(input.label_ids(), &label_ids.into_iter().collect());
                prop_assert_eq!(input.author_id(), author_id);
                prop_assert_eq!(input.flags(), flags);
                // The stored midnight reads back as the day that was sent.
                prop_assert_eq!(midnight_to_date(input.midnight()), Ok(date));
                // A stored post checks again to itself.
                prop_assert_eq!(
                    PostInput::check(
                        input.title(),
                        input.description(),
                        Some(date),
                        input.label_ids().iter().copied(),
                        input.author_id(),
                        input.color(),
                        input.flags()
                    ),
                    Ok(input.clone())
                );
            }
        }

        #[test]
        fn a_post_without_a_date_is_never_accepted(
            title in any::<String>(),
            description in any::<Option<String>>(),
            color in any::<String>(),
        ) {
            prop_assert!(check(&title, description.as_deref(), None, &color).is_err());
        }

        #[test]
        fn a_revision_of_any_post_reads_back_as_itself(
            title in any::<String>(),
            description in any::<Option<String>>(),
            day in proptest::option::of(0_i32..1_000_000),
            label_ids in any::<Vec<i64>>(),
            author_id in any::<Option<i64>>(),
            images in any::<Vec<String>>(),
            (featured, published) in any::<(bool, bool)>(),
            content in any::<Option<String>>(),
        ) {
            let revision = PostRevision {
                title,
                description,
                date: day.and_then(NaiveDate::from_num_days_from_ce_opt),
                label_ids,
                author_id,
                images: json!(images),
                featured,
                published,
                content,
                ..revision()
            };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<PostRevision>(PostRevision::SCHEMA_VERSION, Value::Object(stored.clone())),
                Ok(revision.clone())
            );
            // The same post stored as version 1, without its body, reads
            // back without one.
            let mut v1 = stored;
            v1.remove(CONTENT_FIELD);
            prop_assert_eq!(
                read_snapshot::<PostRevision>(1, Value::Object(v1)),
                Ok(PostRevision { content: None, ..revision })
            );
        }
    }
}
