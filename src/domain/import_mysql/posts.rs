//! The pure part of the posts step (docs/design/data-migration.md §6.1):
//! from a row of the legacy `posts_data` to a row of `posts`. The body is
//! the normaliser's (§7, [`super::bodies`]), and the labels come from
//! `posts_pivot_labels_data` ([`super::labels::PostLinks`], §6.3); this
//! module puts both into the revision snapshot
//! ([`ImportedPost::revision_snapshot`]), beside the values it computes.
//!
//! `id`, `title`, `color`, `index_image`, `featured`, `published` and the two
//! audit instants are copied verbatim (§5.2, §5.3). Five values change, each
//! by a rule of §6.1:
//!
//! - **The gallery** ([`LegacyPost::gallery`], parity SHR-16) becomes the
//!   ordered JSON array that backend3 stores. An array keeps its order. An
//!   object, which Backpack wrote after a removal, becomes the array of its
//!   values in the numeric order of its keys. Every entry must be a file name
//!   `<32 lower-case hex digits>.<extension>`; anything else stops the run in
//!   both modes ([`GalleryRefusal`]), because no rule says what to do with
//!   it and no other row depends on it.
//! - **The date** is stored as the Europe/Budapest midnight of the post's
//!   day (§5.2, ADR 0010 point 2), through `input::stored_day`. That day is
//!   the legacy one after D1 and D5, the defect rules of
//!   [`super::post_dates`], which the step runs first and whose decisions
//!   ([`PostDates`]) [`LegacyPost::import`] takes: one day later for a post
//!   dated one day early, none for a draft with the 1970 sentinel, and the
//!   date that its signed entry gives for a published post with it (§8.1;
//!   research: DECISIONS R53 (D233)). A day without a midnight is a field
//!   rule of the target, which a dry run collects and `apply` stops at (ADR
//!   0047 §2).
//! - **The author** is the legacy one, except for a published post without
//!   one, which gets the author that D2 chose ([`super::published_posts`],
//!   §8.1): the step runs that rule before it writes `authors`, and
//!   [`LegacyPost::import`] takes the outcome ([`PostAuthors`]). An author who
//!   is not in `authors` refuses the post ([`TargetRule::SetAuthor`]).
//! - **The preview token** ([`PreviewToken`], parity POS-H05, ADR 0018 §1.5):
//!   a legacy token is kept byte for byte, so that the preview links editors
//!   already shared keep working; a draft without one gets a new token from
//!   the generator of a new post, which the caller hands in, so this module
//!   stays free of randomness (ADR 0008 rule 1). A legacy token must have
//!   the form that §6.1 documents for every one of them,
//!   [`LEGACY_TOKEN_CHARS`] ASCII letters and digits: the token is a
//!   credential, whoever holds it reads the draft (public-api.md §7.3), and
//!   no save or constraint checks a token that the import copies. One of
//!   another form, an empty one included, refuses its row
//!   ([`TargetRule::LegacyForm`]); the maintainer confirmed this refusal as
//!   built on 2026-12-10 (research: DECISIONS R52 (D230)).
//! - **The description**: one that is empty or only white space becomes
//!   NULL, the one form of "no description" that backend3 stores (parity
//!   SHR-09), as the authors step does. The maintainer confirmed this
//!   reading of §6.1 as built on 2026-12-10 (research: DECISIONS R52
//!   (D230)); no legacy description is empty (research: SYNTHESIS §4.3.1).
//!
//! The copied values still have to meet the post rules of
//! [`crate::domain::posts`], which every admin save meets, with the
//! differences that the specification makes for an imported row (§4.3):
//! nothing is trimmed, and five rules are only reported here, each a named
//! [`Exemption`] (the images without alternative text are reported with
//! the bodies): a title or description over its length limit, a gallery
//! entry that is no image (the legacy non-image entries stay, parity
//! POS-F02), and a draft without a date (POS-H14) or without an index image
//! (POS-H13; a reading of §4.3 that the maintainer confirmed as built on
//! 2026-12-10, research: DECISIONS R52 (D230), and no legacy draft lacks
//! one). What a published post must have is not exempted. D2 gives it an
//! author and D3 stops the import at one without an index image
//! ([`super::published_posts`], POS-H12, POS-H13). One without a date is the
//! table's CHECK's: a dry run lists it and `apply` stops at it.
//!
//! **A title that holds an HTML tag refuses its row** ([`holds_tag`],
//! [`TargetRule::LegacyForm`]). A title is plain text everywhere: it is
//! stored verbatim, searched as it stands (ADR 0020 §2) and shown escaped, so
//! a tag in it would show as its characters, where the legacy sites may
//! have rendered it. The research counted no entity in the titles but did
//! not look for tags (ADR 0020, "Context"), so every run checks it.
//!
//! V4 ([`super::digests`]) compares every column of [`DIGESTS`] with what the
//! step computed ([`LegacyPost::expected_cells`]): the verbatim columns with
//! the legacy row, and the others with their transforms, the body's four
//! columns with what the content write service made of the legacy body
//! ([`ImportedBody`]). That the service's output is right is V5's, which
//! comes with its own slice; V4 says that the row holds it. V11
//! ([`super::times`]) compares the date and the two audit instants with the
//! legacy row and the signed dates ([`LegacyPost::expected_times`]), past the
//! transforms.
//!
//! No message shows a stored value: the gallery's refusals and exemptions
//! name the entry's place, never its file name.

use std::{fmt, num::NonZeroU32};

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde_json::Value;

use super::{
    bodies::ImportedBody,
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail, RunValue},
    post_dates::{PostDates, PostDay, SignedDates},
    published_posts::PostAuthors,
    tables::{ExemptedRow, Exemption, TargetRule},
    times::SourceTime,
    values::RowKey,
};
use crate::domain::{
    input::{self, FieldError, FieldRule},
    media_rules::ImageExtension,
    posts::{
        AUTHOR_ID_FIELD, COLOR_FIELD, DATE_FIELD, DESCRIPTION_FIELD, DESCRIPTION_MAX_CHARS,
        FEATURED_FIELD, IMAGES_FIELD, INDEX_IMAGE_FIELD, PUBLISHED_FIELD, PostRevision,
        TITLE_FIELD, TITLE_MAX_CHARS,
    },
};

/// The legacy table of the posts.
pub const LEGACY_TABLE: &str = "posts_data";

/// The target column of the preview token. The post rules do not name it,
/// because no save sets it.
pub const PREVIEW_TOKEN_COLUMN: &str = "preview_token";

/// How many characters a legacy preview token has: every one of the 573 is
/// this many ASCII letters and digits (data-migration.md §6.1, parity
/// POS-H05).
pub const LEGACY_TOKEN_CHARS: usize = 80;

/// The form of a legacy preview token, as [`TargetRule::LegacyForm`] names
/// it.
pub const LEGACY_TOKEN_FORM: &str = "80 ASCII letters and digits";

/// The form of a legacy title, as [`TargetRule::LegacyForm`] names it.
pub const TITLE_FORM: &str = "plain text without an HTML tag";

/// The target column of the instant the post was created.
pub const CREATED_AT_COLUMN: &str = "created_at";

/// The target column of the instant the post was last changed.
pub const UPDATED_AT_COLUMN: &str = "updated_at";

/// The columns that V11 compares, in the order of
/// [`LegacyPost::expected_times`].
pub const TIME_COLUMNS: [&str; 3] = [DATE_FIELD, CREATED_AT_COLUMN, UPDATED_AT_COLUMN];

/// How V4 compares `posts` ([`LegacyPost::expected_cells`]). The rows are
/// listed in the report: a published post is public, and a draft's row holds
/// a body, the names of its image files or a legacy preview token, none of
/// which anybody can guess (data-migration.md §11.3 weighs a draft without a
/// body).
pub const DIGESTS: DigestedTable = DigestedTable {
    table: "posts",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(TITLE_FIELD),
        DigestColumn::source(COLOR_FIELD),
        DigestColumn::transform(DESCRIPTION_FIELD),
        DigestColumn::transform("content"),
        DigestColumn::transform("content_text"),
        DigestColumn::transform("content_policy"),
        DigestColumn::transform("content_mac"),
        DigestColumn::source(INDEX_IMAGE_FIELD),
        // D2 gives a published post without an author one.
        DigestColumn::transform(AUTHOR_ID_FIELD),
        DigestColumn::transform(IMAGES_FIELD),
        DigestColumn::transform(DATE_FIELD),
        DigestColumn::source(FEATURED_FIELD),
        DigestColumn::source(PUBLISHED_FIELD),
        DigestColumn::source(PREVIEW_TOKEN_COLUMN),
        // Reserved for scheduled publishing: NULL on every row (ADR 0018
        // §1.6).
        DigestColumn::transform("publish_at"),
        DigestColumn::source(CREATED_AT_COLUMN),
        DigestColumn::source(UPDATED_AT_COLUMN),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `posts_data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyPost {
    /// The post's id, which it keeps.
    pub id: NonZeroU32,
    /// The title, as stored.
    pub title: String,
    /// The colour, as stored.
    pub color: String,
    /// The short description, as stored.
    pub description: Option<String>,
    /// The body, the bytes as stored; `None` for NULL (D4). An empty body
    /// is a body.
    pub content: Option<String>,
    /// The index image, `index/<name>` in `posts_images/`, as stored.
    pub index_image: Option<String>,
    /// The author's id, as stored.
    pub author_id: Option<i64>,
    /// The gallery, the JSON value as stored.
    pub images: Value,
    /// The post's calendar day, as stored.
    pub date: Option<NaiveDate>,
    /// When the post was created: a `DATETIME` that Laravel wrote in UTC
    /// (§5.2).
    pub created_at: DateTime<Utc>,
    /// When the post was last changed, as `created_at`.
    pub updated_at: DateTime<Utc>,
    /// Whether the public site features the post.
    pub featured: bool,
    /// Whether the post is published.
    pub published: bool,
    /// The preview token (`previewToken`), as stored.
    pub preview_token: Option<String>,
}

/// A post's gallery as backend3 stores it: file names in order, each of the
/// form that §6.1 requires. Only [`LegacyPost::gallery`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gallery(Vec<String>);

impl Gallery {
    /// The file names, in order.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.0
    }

    /// The JSON array that the `images` column stores.
    #[must_use]
    pub fn to_json(&self) -> Value {
        Value::Array(self.0.iter().cloned().map(Value::String).collect())
    }
}

/// Why a legacy gallery cannot be imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryProblem {
    /// The value is neither an array nor an object.
    NotAGallery {
        /// The JSON kind it is: `null`, `boolean`, `number` or `string`.
        found: &'static str,
    },
    /// An object with a key that is no whole number written without leading
    /// zeros, so the order of its entries is not known.
    KeyNotANumber,
    /// An entry that is no JSON string.
    EntryNotAString {
        /// The entry's place in the gallery's order, counted from 1.
        position: usize,
        /// The JSON kind it is.
        found: &'static str,
    },
    /// An entry that is no file name of the form that §6.1 requires.
    EntryNotAFileName {
        /// The entry's place in the gallery's order, counted from 1.
        position: usize,
    },
}

impl fmt::Display for GalleryProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAGallery { found } => write!(
                f,
                "the value is a JSON {found}, but a gallery is an array or an object of file names"
            ),
            Self::KeyNotANumber => f.write_str(
                "the object has a key that is no whole number written without leading zeros \
                 (such as 0 or 12), so the order of its entries is not known",
            ),
            Self::EntryNotAString { position, found } => {
                write!(f, "entry {position} is a JSON {found}, not a file name")
            }
            Self::EntryNotAFileName { position } => write!(
                f,
                "entry {position} is no file name of the form <32 lower-case hex \
                 digits>.<letters and digits>"
            ),
        }
    }
}

/// A legacy gallery that stops the run in both modes: no rule of
/// data-migration.md says what to make of it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "refusing to import: the legacy table `{LEGACY_TABLE}`, {key}, column `images`: {problem} \
     (data-migration.md §6.1). The editors fix it in the current admin before the final dump, \
     or, where the admin cannot repair the value, the importer needs a rule for it. Never edit \
     the legacy database (ADR 0017 §4)"
)]
pub struct GalleryRefusal {
    /// The post's key.
    pub key: RowKey,
    /// What is wrong with the gallery.
    pub problem: GalleryProblem,
}

/// The preview token that an imported post gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewToken {
    /// The legacy token, byte for byte (POS-H05).
    Legacy(String),
    /// A new token for a draft that had none (ADR 0018 §1.5). It is random,
    /// so V4 and the comparison of two runs leave it out (§11.2).
    New(String),
}

impl PreviewToken {
    /// The token.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Legacy(token) | Self::New(token) => token,
        }
    }

    /// Whether the import generated the token.
    #[must_use]
    pub const fn is_new(&self) -> bool {
        matches!(self, Self::New(_))
    }
}

/// What the import writes for a legacy post: the row's values, which the
/// step sets on the target row, and the values of its revision snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedPost {
    /// The title, verbatim.
    pub title: String,
    /// The colour, verbatim.
    pub color: String,
    /// The description, verbatim, or `None` for none (SHR-09).
    pub description: Option<String>,
    /// The index image, verbatim.
    pub index_image: Option<String>,
    /// The author's id: the legacy one, or D2's for a published post without
    /// one.
    pub author_id: Option<i64>,
    /// The gallery, as an ordered array.
    pub gallery: Gallery,
    /// The post's calendar day after D1 and D5, which the revision snapshot
    /// records.
    pub date: Option<NaiveDate>,
    /// The Europe/Budapest midnight of `date`, which the row stores.
    pub midnight: Option<DateTime<Utc>>,
    /// Whether the public site features the post, verbatim.
    pub featured: bool,
    /// Whether the post is published, verbatim.
    pub published: bool,
    /// The preview token.
    pub preview_token: PreviewToken,
    /// When the post was created, verbatim.
    pub created_at: DateTime<Utc>,
    /// When the post was last changed, verbatim.
    pub updated_at: DateTime<Utc>,
}

impl LegacyPost {
    /// The post's gallery as backend3 stores it, as the module documentation
    /// says.
    ///
    /// # Errors
    ///
    /// [`GalleryRefusal`] for a value that is neither an array nor an
    /// object, an object key that is no whole number, and an entry that is
    /// no file name of the form `<32 lower-case hex digits>.<extension>`.
    pub fn gallery(&self) -> Result<Gallery, GalleryRefusal> {
        let refuse = |problem| GalleryRefusal {
            key: RowKey::id(self.id.get().into()),
            problem,
        };
        let entries: Vec<&Value> = match &self.images {
            Value::Array(entries) => entries.iter().collect(),
            Value::Object(entries) => {
                let mut keyed = entries
                    .iter()
                    .map(|(key, value)| is_index(key).then_some((key, value)))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| refuse(GalleryProblem::KeyNotANumber))?;
                // Without leading zeros, a longer number is a greater one, and
                // two of equal length compare as their digits do. So no key is
                // parsed, and none is too long for the order.
                keyed.sort_by(|(left, _), (right, _)| {
                    (left.len(), left.as_str()).cmp(&(right.len(), right.as_str()))
                });
                keyed.into_iter().map(|(_, value)| value).collect()
            }
            other => {
                return Err(refuse(GalleryProblem::NotAGallery {
                    found: json_kind(other),
                }));
            }
        };
        entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let position = index + 1;
                match entry {
                    Value::String(name) if is_gallery_name(name) => Ok(name.clone()),
                    Value::String(_) => Err(refuse(GalleryProblem::EntryNotAFileName { position })),
                    other => Err(refuse(GalleryProblem::EntryNotAString {
                        position,
                        found: json_kind(other),
                    })),
                }
            })
            .collect::<Result<Vec<String>, _>>()
            .map(Gallery)
    }

    /// Checks the post against the rules of a post save, as the module
    /// documentation says, and returns what the import writes with the rules
    /// the post is exempted from.
    ///
    /// - `gallery`: the post's gallery ([`Self::gallery`]).
    /// - `dates`: what D1 and D5 decided for the run's posts
    ///   ([`PostDates::new`]): the day that the row, its revision snapshot and
    ///   V4 get is [`PostDates::day_of`] this post, the legacy one where
    ///   neither rule found it. `PostDates::default()` keeps every legacy day.
    /// - `authors`: the authors that D2 gives the run's posts
    ///   ([`PostAuthors::author_of`]), which the row, its revision snapshot
    ///   and V4 get in the same way. `PostAuthors::default()` keeps every
    ///   legacy author.
    /// - `new_token`: the generator of a new preview token, called only for
    ///   a post without one (`models::posts::new_preview_token`).
    ///
    /// # Errors
    ///
    /// The [`TargetRule`] of the first field that breaks a rule the import
    /// keeps: a [`TargetRule::Field`] for a title that is empty or only white
    /// space, a [`TargetRule::LegacyForm`] for one that [`holds_tag`], a
    /// [`TargetRule::Field`] for a colour that is not `#rrggbb` as it stands,
    /// then for a day (after D1) without a Budapest midnight that can be
    /// stored; then a [`TargetRule::LegacyForm`] for a legacy preview token
    /// that is not [`LEGACY_TOKEN_CHARS`] ASCII letters and digits; last, a
    /// [`TargetRule::SetAuthor`] for an author of D2's who is not imported.
    pub fn import(
        &self,
        gallery: Gallery,
        dates: &PostDates,
        authors: &PostAuthors,
        new_token: impl FnOnce() -> String,
    ) -> Result<(ImportedPost, Vec<ExemptedRow>), TargetRule> {
        // No limits here: the lengths are only reported.
        input::required_text(TITLE_FIELD, &self.title, usize::MAX).map_err(TargetRule::Field)?;
        if holds_tag(&self.title) {
            return Err(TargetRule::LegacyForm {
                column: TITLE_FIELD,
                form: TITLE_FORM,
            });
        }
        let description = self.description.as_deref();
        input::optional_text(DESCRIPTION_FIELD, description, usize::MAX)
            .map_err(TargetRule::Field)?;
        // Not trimmed: the CHECK `posts_color_format` sees the stored value.
        if !input::is_color(&self.color) {
            return Err(TargetRule::Field(FieldError::new(
                COLOR_FIELD,
                FieldRule::InvalidColor,
            )));
        }
        // D1 moves the day; D5 clears a draft's and gives a published post
        // its entry's date. Every later rule sees the result, as an admin
        // save of the imported row would.
        let date = dates.day_of(self.id, self.date);
        let midnight = date
            .map(|day| input::stored_day(DATE_FIELD, day))
            .transpose()
            .map_err(TargetRule::Field)?;
        if self
            .preview_token
            .as_deref()
            .is_some_and(|token| !is_legacy_token(token))
        {
            return Err(TargetRule::LegacyForm {
                column: PREVIEW_TOKEN_COLUMN,
                form: LEGACY_TOKEN_FORM,
            });
        }
        let author_id = authors.author_of(self.id, self.author_id)?;

        let exempted = self.exemptions(&gallery, date);
        let imported = ImportedPost {
            title: self.title.clone(),
            color: self.color.clone(),
            description: description
                .filter(|text| !input::trim(text).is_empty())
                .map(ToOwned::to_owned),
            index_image: self.index_image.clone(),
            author_id,
            gallery,
            date,
            midnight,
            featured: self.featured,
            published: self.published,
            preview_token: self
                .preview_token
                .clone()
                .map_or_else(|| PreviewToken::New(new_token()), PreviewToken::Legacy),
            created_at: self.created_at,
            updated_at: self.updated_at,
        };
        Ok((imported, exempted))
    }

    /// The save-time rules that the post breaks and the import only reports.
    ///
    /// - `gallery`: the post's gallery.
    /// - `date`: the post's day after D1 and D5: a draft that D5 leaves
    ///   without one is exempted as one without a date in the source is.
    fn exemptions(&self, gallery: &Gallery, date: Option<NaiveDate>) -> Vec<ExemptedRow> {
        let key = || RowKey::id(self.id.get().into());
        let exempted = |field, exemption| ExemptedRow {
            key: key(),
            field,
            exemption,
        };
        let title = ExemptedRow::over_length(self.id, TITLE_FIELD, &self.title, TITLE_MAX_CHARS);
        let description = self.description.as_deref().and_then(|text| {
            ExemptedRow::over_length(self.id, DESCRIPTION_FIELD, text, DESCRIPTION_MAX_CHARS)
        });
        let not_images = gallery
            .names()
            .iter()
            .enumerate()
            .filter(|(_, name)| ImageExtension::from_file_name(name).is_err())
            .map(|(index, _)| {
                exempted(
                    IMAGES_FIELD,
                    Exemption::ImagesOnly {
                        position: index + 1,
                    },
                )
            });
        // A published post without them is refused: by the table's CHECK, and
        // by D3 for the image.
        let draft = !self.published;
        let no_date =
            (draft && date.is_none()).then(|| exempted(DATE_FIELD, Exemption::DateRequired));
        let no_index_image = (draft && self.index_image.is_none())
            .then(|| exempted(INDEX_IMAGE_FIELD, Exemption::IndexImageRequired));
        title
            .into_iter()
            .chain(description)
            .chain(not_images)
            .chain(no_date)
            .chain(no_index_image)
            .collect()
    }

    /// What V4 expects the post's row to hold, in the order of [`DIGESTS`]:
    /// the legacy values of the verbatim columns, and the output of the
    /// transforms for the others. A new preview token and the body's tag are
    /// values of the run (§11.2).
    ///
    /// - `imported`: what [`Self::import`] made of this post.
    /// - `body`: what the content write service made of the legacy body;
    ///   `None` for a post without one, whose body is NULL (D4), with no
    ///   search text, no policy and no tag.
    #[must_use]
    pub fn expected_cells(
        &self,
        imported: &ImportedPost,
        body: Option<&ImportedBody<'_>>,
    ) -> Vec<ExpectedCell> {
        let preview_token = match (&self.preview_token, &imported.preview_token) {
            (_, PreviewToken::New(token)) => {
                ExpectedCell::Run(RunValue::NewPreviewToken, DigestValue::text(token))
            }
            (legacy, PreviewToken::Legacy(_)) => {
                DigestValue::optional_text(legacy.as_deref()).into()
            }
        };
        let tag = body.map_or(ExpectedCell::Value(DigestValue::Null), |body| {
            ExpectedCell::Run(RunValue::ContentMac, DigestValue::text(&body.tag))
        });
        let mut cells: Vec<ExpectedCell> = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::text(&self.title).into(),
            DigestValue::text(&self.color).into(),
            DigestValue::optional_text(imported.description.as_deref()).into(),
            DigestValue::optional_text(body.map(|body| body.html)).into(),
            DigestValue::text(body.map_or("", |body| body.text)).into(),
            DigestValue::optional_text(body.map(|body| body.policy)).into(),
            tag,
            DigestValue::optional_text(self.index_image.as_deref()).into(),
            DigestValue::optional_integer(imported.author_id).into(),
            DigestValue::Json(imported.gallery.to_json()).into(),
            DigestValue::optional_instant(imported.midnight).into(),
            DigestValue::Flag(self.featured).into(),
            DigestValue::Flag(self.published).into(),
            preview_token,
            DigestValue::Null.into(),
            DigestValue::Instant(self.created_at).into(),
            DigestValue::Instant(self.updated_at).into(),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }

    /// The legacy values of the columns [`TIME_COLUMNS`], which V11 compares
    /// with the stored instants (data-migration.md §10): the Budapest midnight
    /// of the post's day, or none, and the two audit instants, which the
    /// legacy row holds in UTC.
    ///
    /// - `signed`: the days that D1 and D5 give, read from the legacy row and
    ///   the signed entries and not from [`Self::import`], whose result this
    ///   is compared with.
    #[must_use]
    pub fn expected_times(&self, signed: &SignedDates) -> [Option<SourceTime>; TIME_COLUMNS.len()] {
        [
            signed
                .day_of(&PostDay::from(self))
                .map(|day| SourceTime::BudapestWall(day.and_time(NaiveTime::MIN))),
            Some(SourceTime::Instant(self.created_at)),
            Some(SourceTime::Instant(self.updated_at)),
        ]
    }
}

impl ImportedPost {
    /// The snapshot of a revision of the imported post (data-migration.md
    /// §5.4): of its `import` revision, with the body that the row stores,
    /// or of its `import_original` one, with the legacy body, when the
    /// normaliser changed it. The two differ in the body alone.
    ///
    /// - `label_ids`: the ids of the post's labels after D8, ascending
    ///   ([`super::labels::PostLinks::label_ids`]).
    /// - `content`: the body, or `None` for a post without one (D4).
    ///
    /// A revision cannot be amended, so both arguments are the row's final
    /// values, although `post_labels` is written after `posts`.
    #[must_use]
    pub fn revision_snapshot(&self, label_ids: Vec<i64>, content: Option<String>) -> PostRevision {
        PostRevision {
            title: self.title.clone(),
            description: self.description.clone(),
            date: self.date,
            label_ids,
            author_id: self.author_id,
            color: self.color.clone(),
            index_image: self.index_image.clone(),
            images: self.gallery.to_json(),
            featured: self.featured,
            published: self.published,
            content,
        }
    }
}

/// Whether `text` holds something that a browser would read as markup: a
/// `<` with a tag name, `/`, `!` or `?` right after it, and a `>` after
/// that, such as `<b>`, `</b>`, `<br />` or `<!-- x -->`.
///
/// - `text`: a plain-text value, such as a legacy title.
///
/// A `<` before anything else (`3 < 4`, `<3`), and one that no `>` closes,
/// is text.
#[must_use]
pub fn holds_tag(text: &str) -> bool {
    text.match_indices('<').any(|(at, _)| {
        let after = &text[at + 1..];
        after
            .starts_with(|next: char| next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?'))
            && after.contains('>')
    })
}

/// Whether `key` is a whole number written without leading zeros: `0`,
/// `7`, `12`, but not `01`, `-1`, `1.0` or an empty key.
fn is_index(key: &str) -> bool {
    !key.is_empty()
        && key.bytes().all(|byte| byte.is_ascii_digit())
        && (key == "0" || !key.starts_with('0'))
}

/// Whether `token` matches `^[A-Za-z0-9]{80}$`, the form of every legacy
/// preview token (data-migration.md §6.1). ASCII only, so its length in
/// bytes is its length in characters.
fn is_legacy_token(token: &str) -> bool {
    token.len() == LEGACY_TOKEN_CHARS && token.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Whether `name` matches `^[0-9a-f]{32}\.[A-Za-z0-9]+$`, the form of every
/// legacy gallery entry (data-migration.md §6.1).
fn is_gallery_name(name: &str) -> bool {
    name.split_once('.').is_some_and(|(stem, extension)| {
        stem.len() == 32
            && stem
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && !extension.is_empty()
            && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

/// The kind of a JSON value, for a message.
const fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::domain::{
        budapest::CHRONO_TZ_LAST_CHANGE_YEAR,
        import_mysql::{
            authors::ImportedAuthors,
            defects::{DefectDetector, DefectsPart},
            options::Mode,
            post_dates::{EarlyDates, PostDay, SentinelDates},
            published_posts::{ChosenAuthors, MissingAuthors, PostNeeds},
            resolutions::{AuthorChoice, PostSentinelDate, ResolutionFile, SENTINEL_DATE},
        },
        posts::{PostFlags, PostInput, PostInputError},
    };

    /// A file name of the gallery's form.
    fn name(stem: char, extension: &str) -> String {
        format!("{}.{extension}", stem.to_string().repeat(32))
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("RFC 3339")
    }

    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a day")
    }

    /// A published post with every field set and a gallery of two images.
    fn post() -> LegacyPost {
        LegacyPost {
            id: NonZeroU32::new(12).expect("an id"),
            title: " Ballagás  2019 ".to_owned(),
            color: "#A0b1C2".to_owned(),
            description: Some("Első sor\r\n &amp; második ".to_owned()),
            content: Some("<p>Els&#337; sor</p>".to_owned()),
            index_image: Some(format!("index/{}", name('e', "JPG"))),
            author_id: Some(4),
            images: json!([name('a', "jpg"), name('b', "png")]),
            date: Some(day(2019, 5, 3)),
            created_at: instant("2019-05-03T08:15:00Z"),
            updated_at: instant("2019-05-04T09:00:30Z"),
            featured: true,
            published: true,
            preview_token: Some("x".repeat(80)),
        }
    }

    fn imported(legacy: &LegacyPost) -> Result<(ImportedPost, Vec<ExemptedRow>), TargetRule> {
        let gallery = legacy.gallery().expect("a gallery");
        legacy.import(
            gallery,
            &PostDates::default(),
            &PostAuthors::default(),
            || panic!("no token is generated"),
        )
    }

    fn exempted(field: &'static str, exemption: Exemption) -> ExemptedRow {
        ExemptedRow {
            key: RowKey::id(12),
            field,
            exemption,
        }
    }

    fn refusal(problem: GalleryProblem) -> GalleryRefusal {
        GalleryRefusal {
            key: RowKey::id(12),
            problem,
        }
    }

    #[test]
    fn a_post_is_imported_verbatim_with_its_day_as_the_budapest_midnight() {
        let legacy = post();
        let (imported, exempted) = imported(&legacy).expect("imported");
        assert_eq!(exempted, Vec::new());
        assert_eq!(imported.title, legacy.title);
        assert_eq!(imported.color, "#A0b1C2");
        assert_eq!(imported.description, legacy.description);
        assert_eq!(imported.index_image, legacy.index_image);
        assert_eq!(imported.author_id, Some(4));
        assert_eq!(imported.gallery.to_json(), legacy.images);
        assert_eq!(imported.date, Some(day(2019, 5, 3)));
        // CEST: the midnight is 22:00 UTC of the day before.
        assert_eq!(imported.midnight, Some(instant("2019-05-02T22:00:00Z")));
        assert_eq!(
            (imported.featured, imported.published),
            (true, true),
            "the flags"
        );
        assert_eq!(imported.preview_token, PreviewToken::Legacy("x".repeat(80)));
        assert_eq!(
            (imported.created_at, imported.updated_at),
            (legacy.created_at, legacy.updated_at)
        );
        // The two revisions of a post whose body changed differ in the body
        // alone (data-migration.md §5.4).
        for content in [
            legacy.content.clone(),
            Some("<p>Első sor</p>".to_owned()),
            None,
        ] {
            assert_eq!(
                imported.revision_snapshot(vec![3, 9], content.clone()),
                PostRevision {
                    title: " Ballagás  2019 ".to_owned(),
                    description: Some("Első sor\r\n &amp; második ".to_owned()),
                    date: Some(day(2019, 5, 3)),
                    label_ids: vec![3, 9],
                    author_id: Some(4),
                    color: "#A0b1C2".to_owned(),
                    index_image: legacy.index_image.clone(),
                    images: legacy.images.clone(),
                    featured: true,
                    published: true,
                    content,
                }
            );
        }
    }

    #[test]
    fn a_title_with_a_tag_is_refused_without_showing_it() {
        for title in [
            "<b>Ballagás</b>",
            "Ballagás<br />",
            "Ballagás</p>",
            "<!-- 2019 --> Ballagás",
            "<?xml?> Ballagás",
            "Ballagás <a\nhref=\"/x\">itt</a>",
        ] {
            let legacy = LegacyPost {
                title: title.to_owned(),
                ..post()
            };
            let refused = imported(&legacy).expect_err(title);
            assert_eq!(
                refused.to_string(),
                "legacy form rule: title is not plain text without an HTML tag",
                "{title}"
            );
        }
        for title in [
            "3 < 4 > 2",
            "Szeretjük <3 > 2",
            "a <b",
            "Ballagás > 2019",
            "<",
            "a<é>",
        ] {
            let legacy = LegacyPost {
                title: title.to_owned(),
                ..post()
            };
            let (imported, _) = imported(&legacy).expect(title);
            assert_eq!(imported.title, title);
        }
    }

    #[test]
    fn a_winter_day_has_its_midnight_at_23_utc() {
        let legacy = LegacyPost {
            date: Some(day(2020, 1, 15)),
            ..post()
        };
        let (imported, _) = imported(&legacy).expect("imported");
        assert_eq!(imported.midnight, Some(instant("2020-01-14T23:00:00Z")));
    }

    /// What a dry run without entries decides for `legacy` alone: D1's or
    /// D5's default, which equals an entry's resolution.
    fn decided(legacy: &LegacyPost) -> PostDates {
        let rows = [PostDay::from(legacy)];
        let empty = ResolutionFile::default();
        let detector = DefectDetector::new(Mode::DryRun, &empty);
        let mut part = DefectsPart::default();
        let early = detector
            .run(&EarlyDates, &rows, &mut part)
            .expect("a dry run goes on");
        let sentinels = detector
            .run(&SentinelDates, &rows, &mut part)
            .expect("a dry run goes on");
        PostDates::new(&early, &sentinels)
    }

    /// The expected cell of the `date` column, the stored midnight (V4).
    fn date_cell(legacy: &LegacyPost, imported: &ImportedPost) -> ExpectedCell {
        cell_of(DATE_FIELD, legacy, imported)
    }

    /// What V4 expects of the column `name` of the imported post, which has no
    /// body.
    fn cell_of(name: &str, legacy: &LegacyPost, imported: &ImportedPost) -> ExpectedCell {
        let index = DIGESTS
            .columns
            .iter()
            .position(|column| column.name == name)
            .expect("compared");
        legacy.expected_cells(imported, None).swap_remove(index)
    }

    #[test]
    fn a_d1_post_gets_the_next_day_in_its_row_its_snapshot_and_its_expected_cell() {
        // public-api.md §17.2: created 2021-10-01 10:00 UTC, dated a day
        // early.
        let legacy = LegacyPost {
            date: Some(day(2021, 9, 30)),
            created_at: instant("2021-10-01T10:00:00Z"),
            ..post()
        };
        // Without the decisions, the legacy day stays.
        let (kept, _) = imported(&legacy).expect("imported");
        assert_eq!(kept.date, Some(day(2021, 9, 30)));

        let dates = decided(&legacy);
        let gallery = legacy.gallery().expect("a gallery");
        let (imported, exempted) = legacy
            .import(gallery, &dates, &PostAuthors::default(), || {
                panic!("no token is generated")
            })
            .expect("imported");
        assert_eq!(exempted, Vec::new());
        assert_eq!(imported.date, Some(day(2021, 10, 1)));
        // The Budapest midnight of 2021-10-01, in CEST.
        let midnight = instant("2021-09-30T22:00:00Z");
        assert_eq!(imported.midnight, Some(midnight));
        assert_eq!(
            imported.revision_snapshot(Vec::new(), None).date,
            Some(day(2021, 10, 1))
        );
        assert_eq!(
            date_cell(&legacy, &imported),
            ExpectedCell::Value(DigestValue::Instant(midnight))
        );
    }

    #[test]
    fn a_d5_draft_has_no_date_is_exempted_and_its_next_save_asks_for_one() {
        let legacy = LegacyPost {
            date: Some(SENTINEL_DATE),
            created_at: instant("2023-05-01T08:00:00Z"),
            published: false,
            ..post()
        };
        // Without the decisions, the sentinel stays.
        let (kept, _) = imported(&legacy).expect("imported");
        assert_eq!(kept.date, Some(SENTINEL_DATE));

        let dates = decided(&legacy);
        let gallery = legacy.gallery().expect("a gallery");
        let (imported, exemptions) = legacy
            .import(gallery, &dates, &PostAuthors::default(), || {
                panic!("no token is generated")
            })
            .expect("imported");
        assert_eq!((imported.date, imported.midnight), (None, None));
        assert_eq!(imported.revision_snapshot(Vec::new(), None).date, None);
        assert_eq!(
            date_cell(&legacy, &imported),
            ExpectedCell::Value(DigestValue::Null)
        );
        // Listed as a draft without a date in the source is.
        assert_eq!(exemptions, [exempted(DATE_FIELD, Exemption::DateRequired)]);
        // The next save of the imported draft, as it stands, is refused
        // until it has a date (ADR 0018 §1.3).
        let save = |date| {
            PostInput::check(
                &imported.title,
                imported.description.as_deref(),
                date,
                Vec::new(),
                imported.author_id,
                &imported.color,
                PostFlags {
                    featured: imported.featured,
                    published: imported.published,
                },
            )
        };
        assert_eq!(save(None).err(), Some(PostInputError::DateRequired));
        assert!(save(Some(day(2026, 12, 10))).is_ok());
    }

    /// research: DECISIONS R53 (D233): a published post with the sentinel
    /// is D5's too. It keeps a date, so it gets the one its signed entry
    /// gives, in its row, its snapshot and its expected cell, and is not
    /// exempted; without an entry nothing dates it, and the source date
    /// stays in the rows that a dry run rolls back.
    #[test]
    fn a_published_d5_post_gets_its_entry_date_and_without_one_keeps_the_sentinel() {
        let legacy = LegacyPost {
            date: Some(SENTINEL_DATE),
            created_at: instant("2023-05-01T08:00:00Z"),
            published: true,
            ..post()
        };
        let signed = crate::domain::import_mysql::resolutions::parse(
            "version = 1\n[[post_sentinel_date]]\npost_id = 12\nexpect_date = 1970-01-01\n\
             set_date = 2023-05-02\n",
        )
        .expect("a valid file");
        let rows = [PostDay::from(&legacy)];
        let decided = |file: &ResolutionFile| {
            let detector = DefectDetector::new(Mode::DryRun, file);
            let mut part = DefectsPart::default();
            let early = detector
                .run(&EarlyDates, &rows, &mut part)
                .expect("a dry run goes on");
            let sentinels = detector
                .run(&SentinelDates, &rows, &mut part)
                .expect("a dry run goes on");
            PostDates::new(&early, &sentinels)
        };

        let gallery = legacy.gallery().expect("a gallery");
        let (imported, exemptions) = legacy
            .import(
                gallery.clone(),
                &decided(&signed),
                &PostAuthors::default(),
                || panic!("no token is generated"),
            )
            .expect("imported");
        assert_eq!(imported.date, Some(day(2023, 5, 2)));
        // The Budapest midnight of 2023-05-02, in CEST.
        let midnight = instant("2023-05-01T22:00:00Z");
        assert_eq!(imported.midnight, Some(midnight));
        assert_eq!(
            imported.revision_snapshot(Vec::new(), None).date,
            Some(day(2023, 5, 2))
        );
        assert_eq!(
            date_cell(&legacy, &imported),
            ExpectedCell::Value(DigestValue::Instant(midnight))
        );
        assert_eq!(exemptions, Vec::new());

        let (kept, exemptions) = legacy
            .import(
                gallery,
                &decided(&ResolutionFile::default()),
                &PostAuthors::default(),
                || panic!("no token is generated"),
            )
            .expect("imported");
        assert_eq!(kept.date, Some(SENTINEL_DATE));
        assert_eq!(exemptions, Vec::new());
    }

    /// D2 gives a published post without an author one, in its row, its
    /// snapshot and its expected cell; an author who is not imported refuses
    /// the post, and a draft keeps none.
    #[test]
    fn a_d2_post_gets_its_author_everywhere_and_a_draft_keeps_none() {
        let legacy = LegacyPost {
            author_id: None,
            ..post()
        };
        let draft = LegacyPost {
            published: false,
            ..legacy.clone()
        };
        let authors_of = |legacy: &LegacyPost, refused: &[i64]| {
            let file = ResolutionFile::default();
            let decisions = DefectDetector::new(Mode::DryRun, &file)
                .run(
                    &MissingAuthors,
                    &[PostNeeds::from(legacy)],
                    &mut DefectsPart::default(),
                )
                .expect("a dry run goes on");
            ChosenAuthors::new(&decisions).resolve(&ImportedAuthors {
                legacy: BTreeSet::from([4]),
                refused: refused.iter().copied().collect(),
                generic: Some(58),
            })
        };
        let import = |legacy: &LegacyPost, authors: &PostAuthors| {
            let gallery = legacy.gallery().expect("a gallery");
            legacy.import(gallery, &PostDates::default(), authors, || {
                panic!("no token is generated")
            })
        };
        for (legacy, author) in [(&legacy, Some(58)), (&draft, None)] {
            let (imported, _) =
                import(legacy, &authors_of(legacy, &[])).expect("the author is imported");
            assert_eq!(imported.author_id, author);
            assert_eq!(
                imported.revision_snapshot(Vec::new(), None).author_id,
                author
            );
            assert_eq!(
                cell_of(AUTHOR_ID_FIELD, legacy, &imported),
                DigestValue::optional_integer(author).into()
            );
        }
        assert_eq!(
            import(&legacy, &authors_of(&legacy, &[58])).expect_err("author 58 is refused"),
            TargetRule::SetAuthor {
                choice: AuthorChoice::Generic,
                left_out: true,
            }
        );
    }

    #[test]
    fn an_object_gallery_becomes_the_array_of_its_values_in_numeric_key_order() {
        // data-migration.md §6.1 and public-api.md §17.2: Backpack's object
        // after a removal, whose keys sort otherwise as text.
        let legacy = LegacyPost {
            images: json!({ "10": name('c', "jpg"), "2": name('b', "jpg"), "0": name('a', "jpg") }),
            ..post()
        };
        let gallery = legacy.gallery().expect("a gallery");
        assert_eq!(
            gallery.names(),
            [name('a', "jpg"), name('b', "jpg"), name('c', "jpg")]
        );
        assert_eq!(
            gallery.to_json(),
            json!([name('a', "jpg"), name('b', "jpg"), name('c', "jpg")])
        );
        // An array keeps its order, and both may be empty.
        for (images, expected) in [
            (
                json!([name('c', "gif"), name('a', "jpg")]),
                vec![name('c', "gif"), name('a', "jpg")],
            ),
            (json!([]), vec![]),
            (json!({}), vec![]),
            (
                json!({ "100": name('d', "jpg"), "99": name('c', "jpg") }),
                vec![name('c', "jpg"), name('d', "jpg")],
            ),
        ] {
            let legacy = LegacyPost {
                images: images.clone(),
                ..post()
            };
            assert_eq!(
                legacy.gallery().expect("a gallery").names(),
                expected,
                "{images}"
            );
        }
    }

    #[test]
    fn a_gallery_of_another_shape_stops_the_run_naming_the_row_and_the_entry_only() {
        let secret = format!("{}.jpg", "F".repeat(32));
        for (images, problem) in [
            (json!(null), GalleryProblem::NotAGallery { found: "null" }),
            (
                json!("a.jpg"),
                GalleryProblem::NotAGallery { found: "string" },
            ),
            (json!(3), GalleryProblem::NotAGallery { found: "number" }),
            (
                json!(true),
                GalleryProblem::NotAGallery { found: "boolean" },
            ),
            (
                json!({ "01": name('a', "jpg") }),
                GalleryProblem::KeyNotANumber,
            ),
            (
                json!({ "a": name('a', "jpg") }),
                GalleryProblem::KeyNotANumber,
            ),
            (
                json!({ "-1": name('a', "jpg") }),
                GalleryProblem::KeyNotANumber,
            ),
            (
                json!({ "": name('a', "jpg") }),
                GalleryProblem::KeyNotANumber,
            ),
            (
                json!([name('a', "jpg"), [name('b', "jpg")]]),
                GalleryProblem::EntryNotAString {
                    position: 2,
                    found: "array",
                },
            ),
            (
                json!({ "1": null, "0": name('a', "jpg") }),
                GalleryProblem::EntryNotAString {
                    position: 2,
                    found: "null",
                },
            ),
            (
                json!([secret]),
                GalleryProblem::EntryNotAFileName { position: 1 },
            ),
            (
                json!([name('a', "jpg"), format!("{}.jpg", "a".repeat(31))]),
                GalleryProblem::EntryNotAFileName { position: 2 },
            ),
            (
                json!([format!("{}.", "a".repeat(32))]),
                GalleryProblem::EntryNotAFileName { position: 1 },
            ),
            (
                json!([format!("{}.tar.gz", "a".repeat(32))]),
                GalleryProblem::EntryNotAFileName { position: 1 },
            ),
            (
                json!(["a".repeat(32)]),
                GalleryProblem::EntryNotAFileName { position: 1 },
            ),
        ] {
            let legacy = LegacyPost {
                images: images.clone(),
                ..post()
            };
            let error = legacy.gallery().expect_err("refused");
            assert_eq!(error, refusal(problem), "{images}");
            assert!(!error.to_string().contains(&secret), "{error}");
        }
        assert_eq!(
            refusal(GalleryProblem::EntryNotAFileName { position: 2 }).to_string(),
            "refusing to import: the legacy table `posts_data`, id 12, column `images`: entry 2 \
             is no file name of the form <32 lower-case hex digits>.<letters and digits> \
             (data-migration.md §6.1). The editors fix it in the current admin before the final \
             dump, or, where the admin cannot repair the value, the importer needs a rule for it. \
             Never edit the legacy database (ADR 0017 §4)"
        );
        for (problem, text) in [
            (
                GalleryProblem::NotAGallery { found: "null" },
                "the value is a JSON null, but a gallery is an array or an object of file names",
            ),
            (
                GalleryProblem::KeyNotANumber,
                "the object has a key that is no whole number written without leading zeros \
                 (such as 0 or 12), so the order of its entries is not known",
            ),
            (
                GalleryProblem::EntryNotAString {
                    position: 4,
                    found: "object",
                },
                "entry 4 is a JSON object, not a file name",
            ),
        ] {
            assert_eq!(problem.to_string(), text);
        }
    }

    #[test]
    fn a_non_image_entry_is_kept_and_exempted_by_its_position() {
        // §6.1: the PDFs and the `.asd` and `.mp3` stay; an upper-case
        // extension is still an image.
        let legacy = LegacyPost {
            images: json!([
                name('a', "JPG"),
                name('b', "pdf"),
                name('c', "webp"),
                name('d', "mp3"),
                name('e', "jfif"),
                name('f', "asd"),
            ]),
            ..post()
        };
        let (imported, exemptions) = imported(&legacy).expect("imported");
        assert_eq!(imported.gallery.to_json(), legacy.images);
        assert_eq!(
            exemptions,
            [2, 4, 6].map(|position| exempted(IMAGES_FIELD, Exemption::ImagesOnly { position }))
        );
    }

    #[test]
    fn a_legacy_token_is_kept_byte_for_byte_and_a_missing_one_is_generated() {
        let legacy = LegacyPost {
            preview_token: Some("Ab9".repeat(26) + "zZ"),
            ..post()
        };
        let (imported_legacy, _) = imported(&legacy).expect("imported");
        assert_eq!(
            imported_legacy.preview_token.as_str(),
            "Ab9".repeat(26) + "zZ"
        );
        assert!(!imported_legacy.preview_token.is_new());

        let draft = LegacyPost {
            preview_token: None,
            published: false,
            ..post()
        };
        let gallery = draft.gallery().expect("a gallery");
        let mut calls = 0;
        let (imported_new, _) = draft
            .import(
                gallery,
                &PostDates::default(),
                &PostAuthors::default(),
                || {
                    calls += 1;
                    "n".repeat(32)
                },
            )
            .expect("imported");
        assert_eq!(calls, 1);
        assert_eq!(
            imported_new.preview_token,
            PreviewToken::New("n".repeat(32))
        );
        assert!(imported_new.preview_token.is_new());
    }

    #[test]
    fn a_draft_without_a_date_or_an_index_image_is_exempted_and_a_published_post_is_not() {
        let draft = LegacyPost {
            date: None,
            index_image: None,
            author_id: None,
            published: false,
            featured: false,
            ..post()
        };
        let (imported_draft, exemptions) = imported(&draft).expect("imported");
        assert_eq!((imported_draft.date, imported_draft.midnight), (None, None));
        assert_eq!(
            imported_draft.revision_snapshot(Vec::new(), None).date,
            None
        );
        assert_eq!(
            exemptions,
            [
                exempted(DATE_FIELD, Exemption::DateRequired),
                exempted(INDEX_IMAGE_FIELD, Exemption::IndexImageRequired),
            ]
        );
        // The table's CHECKs refuse these; the import neither exempts nor
        // refuses them itself.
        let published = LegacyPost {
            published: true,
            ..draft
        };
        let (_, exemptions) = imported(&published).expect("left to the CHECKs");
        assert_eq!(exemptions, Vec::new());
    }

    #[test]
    fn texts_over_their_limits_are_exempted_and_an_empty_description_becomes_null() {
        let (title, description) = ("Ő".repeat(255), "ű".repeat(1024));
        let within = LegacyPost {
            title: title.clone(),
            description: Some(description.clone()),
            ..post()
        };
        assert_eq!(imported(&within).expect("imported").1, Vec::new());
        let over = LegacyPost {
            title: format!("{title}x"),
            description: Some(format!("{description}xy")),
            ..post()
        };
        assert_eq!(
            imported(&over).expect("imported").1,
            [
                exempted(
                    TITLE_FIELD,
                    Exemption::LengthLimit {
                        chars: 256,
                        max: 255
                    }
                ),
                exempted(
                    DESCRIPTION_FIELD,
                    Exemption::LengthLimit {
                        chars: 1026,
                        max: 1024
                    }
                ),
            ]
        );
        for description in [None, Some(""), Some(" \r\n"), Some("\u{a0}\u{feff}")] {
            let legacy = LegacyPost {
                description: description.map(ToOwned::to_owned),
                ..post()
            };
            let (imported, _) = imported(&legacy).expect("imported");
            assert_eq!(imported.description, None, "{description:?}");
        }
    }

    #[test]
    fn a_blank_title_a_colour_off_the_pattern_and_a_day_without_a_midnight_are_refused() {
        let refused = |legacy: LegacyPost| imported(&legacy).expect_err("refused");
        let field = |field, rule| TargetRule::Field(FieldError::new(field, rule));
        for title in ["", " \u{a0}\n"] {
            assert_eq!(
                refused(LegacyPost {
                    title: title.to_owned(),
                    ..post()
                }),
                field(TITLE_FIELD, FieldRule::Required)
            );
        }
        for color in ["", "#abc", " #aabbcc", "#aabbcg", "aabbcc"] {
            assert_eq!(
                refused(LegacyPost {
                    color: color.to_owned(),
                    ..post()
                }),
                field(COLOR_FIELD, FieldRule::InvalidColor),
                "{color:?}"
            );
        }
        assert_eq!(
            refused(LegacyPost {
                date: Some(day(CHRONO_TZ_LAST_CHANGE_YEAR + 1, 1, 1)),
                ..post()
            }),
            field(
                DATE_FIELD,
                FieldRule::InvalidDay {
                    max_year: CHRONO_TZ_LAST_CHANGE_YEAR
                }
            )
        );
    }

    #[test]
    fn a_legacy_token_of_another_form_refuses_the_row_without_showing_it() {
        // §6.1: every legacy token is 80 ASCII letters and digits. Anything
        // else, an empty token included, is a credential of a form that
        // no rule was written for.
        let form = TargetRule::LegacyForm {
            column: PREVIEW_TOKEN_COLUMN,
            form: LEGACY_TOKEN_FORM,
        };
        for token in [
            String::new(),
            "a".repeat(79),
            "a".repeat(81),
            "a".repeat(32),
            format!("{}-", "a".repeat(79)),
            format!("{}+", "a".repeat(79)),
            format!("{} ", "a".repeat(79)),
            // 80 characters, but not ASCII.
            format!("{}ő", "a".repeat(79)),
            "ő".repeat(40),
        ] {
            let draft = LegacyPost {
                preview_token: Some(token.clone()),
                published: false,
                ..post()
            };
            let refused = imported(&draft).expect_err("refused");
            assert_eq!(refused, form, "{token:?}");
            assert!(
                token.is_empty() || !refused.to_string().contains(&token),
                "{refused}"
            );
        }
        // The field rules come first, as the columns do.
        let both = LegacyPost {
            color: "#abc".to_owned(),
            preview_token: Some(String::new()),
            ..post()
        };
        assert_eq!(
            imported(&both).expect_err("refused"),
            TargetRule::Field(FieldError::new(COLOR_FIELD, FieldRule::InvalidColor))
        );
        assert_eq!(
            form.to_string(),
            "legacy form rule: preview_token is not 80 ASCII letters and digits"
        );
        assert!(LEGACY_TOKEN_FORM.starts_with(&format!("{LEGACY_TOKEN_CHARS} ")));
    }

    #[test]
    fn the_expected_times_are_the_legacy_ones_with_the_signed_date() {
        let legacy = post();
        let audit = [
            Some(SourceTime::Instant(legacy.created_at)),
            Some(SourceTime::Instant(legacy.updated_at)),
        ];
        let midnight =
            |day: NaiveDate| Some(SourceTime::BudapestWall(day.and_time(NaiveTime::MIN)));
        let none = SignedDates::default();
        assert_eq!(TIME_COLUMNS, ["date", "created_at", "updated_at"]);
        // Created before D1's cut-off: the day after the legacy one.
        let next = legacy.date.and_then(|day| day.succ_opt()).expect("a day");
        assert_eq!(
            legacy.expected_times(&none),
            [midnight(next), audit[0], audit[1]]
        );
        // A post without a date has none, and a sentinel its entry's.
        let undated = LegacyPost {
            date: None,
            ..legacy.clone()
        };
        assert_eq!(undated.expected_times(&none), [None, audit[0], audit[1]]);
        let sentinel = LegacyPost {
            date: Some(SENTINEL_DATE),
            ..legacy
        };
        let signed = SignedDates::new(&[PostSentinelDate {
            post_id: sentinel.id,
            set_date: Some(day(2020, 5, 6)),
        }]);
        assert_eq!(
            sentinel.expected_times(&signed),
            [midnight(day(2020, 5, 6)), audit[0], audit[1]]
        );
    }

    #[test]
    fn the_expected_cells_hold_the_legacy_values_the_transforms_and_the_runs_values() {
        let legacy = LegacyPost {
            images: json!({ "1": name('b', "jpg"), "0": name('a', "jpg") }),
            description: Some(" ".to_owned()),
            ..post()
        };
        let (imported, _) = imported(&legacy).expect("imported");
        let body = ImportedBody {
            html: "<p>Törzs</p>",
            text: "Törzs",
            policy: "content-v3",
            tag: "a tag".to_owned(),
        };
        let value = |text: &str| ExpectedCell::Value(DigestValue::text(text));
        let null = || ExpectedCell::Value(DigestValue::Null);
        let cells = legacy.expected_cells(&imported, Some(&body));
        assert_eq!(
            cells,
            [
                ExpectedCell::Value(DigestValue::Integer(legacy.id.get().into())),
                value(" Ballagás  2019 "),
                value("#A0b1C2"),
                null(),
                value("<p>Törzs</p>"),
                value("Törzs"),
                value("content-v3"),
                ExpectedCell::Run(RunValue::ContentMac, DigestValue::text("a tag")),
                value(&format!("index/{}", name('e', "JPG"))),
                ExpectedCell::Value(DigestValue::Integer(4)),
                ExpectedCell::Value(DigestValue::Json(json!([
                    name('a', "jpg"),
                    name('b', "jpg")
                ]))),
                ExpectedCell::Value(DigestValue::Instant(instant("2019-05-02T22:00:00Z"))),
                ExpectedCell::Value(DigestValue::Flag(true)),
                ExpectedCell::Value(DigestValue::Flag(true)),
                value(&"x".repeat(80)),
                null(),
                ExpectedCell::Value(DigestValue::Instant(instant("2019-05-03T08:15:00Z"))),
                ExpectedCell::Value(DigestValue::Instant(instant("2019-05-04T09:00:30Z"))),
                null(),
                null(),
                null(),
                null(),
            ]
        );
        assert_eq!(cells.len(), DIGESTS.columns.len());

        // A draft without a body and without a token: the new token is the
        // run's, and the body's columns are empty.
        let draft = LegacyPost {
            preview_token: None,
            published: false,
            content: None,
            ..legacy
        };
        let gallery = draft.gallery().expect("a gallery");
        let (imported, _) = draft
            .import(
                gallery,
                &PostDates::default(),
                &PostAuthors::default(),
                || "n".repeat(32),
            )
            .expect("imported");
        let cells = draft.expected_cells(&imported, None);
        let cell = |name: &str| {
            let index = DIGESTS
                .columns
                .iter()
                .position(|column| column.name == name)
                .expect("compared");
            cells[index].clone()
        };
        assert_eq!(
            cell(PREVIEW_TOKEN_COLUMN),
            ExpectedCell::Run(
                RunValue::NewPreviewToken,
                DigestValue::text(&"n".repeat(32))
            )
        );
        assert_eq!(cell("content"), null());
        assert_eq!(cell("content_text"), value(""));
        assert_eq!(cell("content_policy"), null());
        assert_eq!(cell("content_mac"), null());
    }

    /// A gallery name of the required form, or one that is not.
    fn any_name() -> impl Strategy<Value = String> {
        prop_oneof![
            ("[0-9a-f]{32}", "[A-Za-z0-9]{1,5}").prop_map(|(stem, ext)| format!("{stem}.{ext}")),
            "[0-9a-zA-Z.]{0,40}",
        ]
    }

    proptest! {
        /// Whatever the object's keys, the gallery lists its values in the
        /// numeric order of the keys, and refuses exactly the names that do
        /// not match the pattern of §6.1.
        #[test]
        fn an_object_gallery_is_ordered_by_its_numeric_keys(
            entries in proptest::collection::btree_map(0u64..100_000, any_name(), 0..8),
        ) {
            let object: serde_json::Map<String, Value> = entries
                .iter()
                .map(|(key, name)| (key.to_string(), Value::String(name.clone())))
                .collect();
            let legacy = LegacyPost { images: Value::Object(object), ..post() };
            let pattern = |name: &str| {
                let parts: Vec<&str> = name.splitn(2, '.').collect();
                parts.len() == 2
                    && parts[0].len() == 32
                    && parts[0].chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    && !parts[1].is_empty()
                    && parts[1].chars().all(|c| c.is_ascii_alphanumeric())
            };
            // A BTreeMap of numbers iterates in numeric order.
            let ordered: Vec<String> = entries.values().cloned().collect();
            match ordered.iter().position(|name| !pattern(name)) {
                None => {
                    let gallery = legacy.gallery().expect("a gallery");
                    prop_assert_eq!(gallery.names(), &ordered[..]);
                }
                Some(index) => prop_assert_eq!(
                    legacy.gallery(),
                    Err(refusal(GalleryProblem::EntryNotAFileName { position: index + 1 }))
                ),
            }
        }

        /// The import refuses what a post save refuses, but for an exempted
        /// rule, and keeps what it imports verbatim.
        #[test]
        fn the_import_keeps_the_rules_of_a_post_save(
            title in "[ a-zőű]{0,3}|[a-zőű]{250,260}",
            description in proptest::option::of("[ \\n]{0,3}|[ a-zőű]{0,5}|[a-zőű]{1020,1030}"),
            color in "#[0-9a-fA-F]{6}|#[0-9a-g]{5,6}| #[0-9a-f]{6}",
            date in proptest::option::of(
                (1984i32..=CHRONO_TZ_LAST_CHANGE_YEAR + 2, 1u32..=12, 1u32..=28)
                    .prop_map(|(year, month, number)| day(year, month, number)),
            ),
            published in any::<bool>(),
        ) {
            let legacy = LegacyPost {
                title: title.clone(),
                description: description.clone(),
                color: color.clone(),
                date,
                published,
                ..post()
            };
            let saved = PostInput::check(
                &title,
                description.as_deref(),
                date,
                Vec::new(),
                legacy.author_id,
                &color,
                PostFlags { featured: legacy.featured, published },
            );
            match imported(&legacy) {
                Ok((imported, exemptions)) => {
                    prop_assert_eq!(&imported.title, &title);
                    prop_assert_eq!(&imported.color, &color);
                    let date_exempted = exemptions
                        .iter()
                        .any(|row| row.exemption == Exemption::DateRequired);
                    prop_assert_eq!(date_exempted, date.is_none() && !published);
                    match saved {
                        Ok(saved) => {
                            prop_assert!(exemptions.is_empty(), "{:?}", exemptions);
                            prop_assert_eq!(
                                imported.description.as_deref().map(input::trim),
                                saved.description()
                            );
                        }
                        // A save refuses what the import only reports: a text
                        // over its limit, or a missing date.
                        Err(PostInputError::DateRequired) => prop_assert!(date.is_none()),
                        Err(PostInputError::Field(error)) => prop_assert!(
                            exemptions.iter().any(|row| row.field == error.field),
                            "{} without an exemption",
                            error
                        ),
                        Err(PostInputError::IndexImageRequired) => {
                            prop_assert!(false, "no save check asks for the index image");
                        }
                    }
                }
                // Every refusal of the import is a field rule that a save
                // keeps too, and the save makes the same refusal once it gets
                // to that field, but for a colour with white space around it,
                // which a save trims and the CHECK sees as it is.
                Err(refused) => {
                    let TargetRule::Field(refused) = refused else {
                        // The token of `post()` has the legacy form.
                        return Err(TestCaseError::fail(format!("refused by {refused}")));
                    };
                    // A save checks the title, the description, the date and
                    // then the colour, with the limits that the import only
                    // reports.
                    let title_passes =
                        input::required_text(TITLE_FIELD, &title, TITLE_MAX_CHARS).is_ok();
                    let description_passes = input::optional_text(
                        DESCRIPTION_FIELD,
                        description.as_deref(),
                        DESCRIPTION_MAX_CHARS,
                    )
                    .is_ok();
                    let date_passes =
                        date.is_some_and(|day| input::stored_day(DATE_FIELD, day).is_ok());
                    let save_reaches_it = match refused.field {
                        TITLE_FIELD => true,
                        DATE_FIELD => title_passes && description_passes,
                        COLOR_FIELD => title_passes && description_passes && date_passes,
                        other => {
                            return Err(TestCaseError::fail(format!("the import refused {other}")));
                        }
                    };
                    match saved {
                        Ok(_) => {
                            prop_assert_eq!(
                                &refused,
                                &FieldError::new(COLOR_FIELD, FieldRule::InvalidColor)
                            );
                            prop_assert_ne!(input::trim(&color), color.as_str());
                        }
                        Err(saved) => if save_reaches_it {
                            prop_assert_eq!(saved, PostInputError::Field(refused));
                        },
                    }
                }
            }
        }

        /// A legacy token is kept byte for byte exactly when it has the
        /// legacy form, 80 ASCII letters and digits; any other refuses the
        /// row, a draft's as a published post's.
        #[test]
        fn a_legacy_token_is_kept_exactly_when_it_has_the_legacy_form(
            token in prop_oneof![
                "[A-Za-z0-9]{80}",
                "[A-Za-z0-9]{0,79}|[A-Za-z0-9]{81,90}",
                "[A-Za-z0-9 +/=ő-]{78,82}",
            ],
            published in any::<bool>(),
        ) {
            let legacy = LegacyPost {
                preview_token: Some(token.clone()),
                published,
                ..post()
            };
            let has_form = token.chars().count() == LEGACY_TOKEN_CHARS
                && token.chars().all(|character| character.is_ascii_alphanumeric());
            match imported(&legacy) {
                Ok((imported, _)) => {
                    prop_assert!(has_form, "{:?}", token);
                    prop_assert_eq!(imported.preview_token, PreviewToken::Legacy(token));
                }
                Err(refused) => {
                    prop_assert!(!has_form, "{:?}", token);
                    prop_assert_eq!(
                        refused,
                        TargetRule::LegacyForm {
                            column: PREVIEW_TOKEN_COLUMN,
                            form: LEGACY_TOKEN_FORM,
                        }
                    );
                }
            }
        }
    }
}
