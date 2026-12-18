//! The pure rules of the issues of the student paper Diáktoll,
//! „Diáktoll-számok” (parity NEW-04; ADR 0009, ADR 0010, ADR 0011 §4, ADR
//! 0019 §5, ADR 0020, ADR 0021 §6; public-api.md §6.14).
//!
//! - The list contract of `GET /api/admin/diaktoll-issues` ([`LIST`]): the
//!   fields a list of issues may be sorted on and the filters it takes. The
//!   issues come by date, the latest first, as the public site lists them
//!   (public-api.md §7.17: `issueDate DESC, id DESC`).
//! - The fields of an issue save ([`DiaktollInput::check`]), in the order of
//!   the issue form: the title, 1 to [`TITLE_MAX_CHARS`] characters; the
//!   issue's calendar day, required, with a Budapest midnight that can be
//!   stored (ADR 0010 point 2, ADR 0041 §2); the PDF, the path of a PDF of
//!   the media library in [`PDF_FOLDER`] (ADR 0019 §5); the cover, none or
//!   the path of an image of the media library; and whether the public site
//!   lists the issue. Every limit and CHECK of the `diaktoll_issues` table is
//!   checked here, so a value that the database would refuse is a field
//!   error first, never a server error (SHR-13).
//! - The revision snapshot of an issue ([`DiaktollRevision`], version 1),
//!   which every create and update writes (ADR 0011 §4).
//!
//! **The files are media-library files**, not owned files (ADR 0011 §6, ADR
//! 0015 §5): an issue stores their paths below `media.root`, which the
//! admin's picker hands over, and no purge removes them
//! (`super::library_refs` has the path rules). Whether the PDF's file is
//! there and holds a PDF is the model's to read and [`check_pdf_file`]'s to
//! judge: a create checks it, and so does an update that picks another PDF.
//! An update that keeps the stored PDF does not read it again: the file was
//! checked when it was picked, and the library may rename or delete it later
//! whatever a save saw, so an editor must still be able to change the title
//! or take an issue off the site whose file has gone meanwhile.
//!
//! The terms are ADR 0021 §6's: the screen is „Diáktoll-számok”, an issue a
//! „Diáktoll-szám”.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError, FieldRule},
    library_refs,
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    media_paths::UploadsPath,
    revision::RevisionSnapshot,
    storage_rules::library_file_url,
};

/// The title field of an issue save, as the request DTO spells it
/// (`dtos::admin::diaktoll::DiaktollIssueRequest`), and its column.
pub const TITLE_FIELD: &str = "title";

/// The date field of an issue save, as the request DTO spells it, and its
/// column.
pub const DATE_FIELD: &str = "date";

/// The PDF field of an issue save, as the request DTO spells it, and its
/// column: the PDF's path in the media library.
pub const PDF_FIELD: &str = "pdf";

/// The cover field of an issue save, as the request DTO spells it, and its
/// column: the cover image's path in the media library, or none.
pub const COVER_IMAGE_FIELD: &str = "cover_image";

/// The published field of an issue save, as the request DTO spells it, and
/// its column.
pub const PUBLISHED_FIELD: &str = "published";

/// The most characters of an issue's title, once trimmed: the limit of the
/// other one-line titles of the admin (ADR 0009, "Column types"). The
/// titles are short, such as „2021 ősz” (public-api.md §6.14).
pub const TITLE_MAX_CHARS: usize = 255;

/// The folder of the media library whose PDFs an issue takes, and the ones
/// below it: every Diáktoll PDF lives under `/storage/uploads/diaktoll/`
/// (ADR 0019 §5, public-api.md §2.3). The table's CHECK
/// `diaktoll_issues_pdf_in_folder` holds the same folder.
pub const PDF_FOLDER: &str = "uploads/diaktoll";

/// The fields of an issue save, checked: what a create or an update writes,
/// and nothing else (parity SHR-10).
///
/// The only way to build one is [`DiaktollInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DiaktollInput {
    /// The trimmed title, 1 to [`TITLE_MAX_CHARS`] characters.
    title: String,
    /// The Budapest midnight of the issue's calendar day.
    date: DateTime<Utc>,
    /// The PDF's path in [`PDF_FOLDER`], as sent.
    pdf: UploadsPath,
    /// The cover image's path, as sent, or `None`.
    cover_image: Option<String>,
    /// Whether the public site lists the issue.
    published: bool,
}

impl DiaktollInput {
    /// Checks the five fields of an issue save, in the order the issue form
    /// shows them, and returns the values to store.
    ///
    /// - `title`: the title as the request sent it.
    /// - `date`: the issue's calendar day as the request sent it, `None` for
    ///   `null` (an empty date input).
    /// - `pdf`: the PDF's path in the media library as the request sent it.
    /// - `cover_image`: the cover image's path as the request sent it, or
    ///   `None` for `null`.
    /// - `published`: whether the public site lists the issue.
    ///
    /// The title is trimmed (SHR-09); the paths are kept byte for byte
    /// (`super::library_refs`). The PDF's file is not read here: the caller
    /// reads it when [`DiaktollInput::pdf_needs_check`] says so and judges it
    /// with [`check_pdf_file`].
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule: the title
    /// when it is empty, holds U+0000 or is longer than [`TITLE_MAX_CHARS`]
    /// characters (`super::input::required_text`); the date when it is
    /// `None` ([`FieldRule::Required`]) or has no Budapest midnight that can
    /// be stored (`super::input::stored_day`); the PDF
    /// (`super::library_refs::library_pdf` in [`PDF_FOLDER`]); then the
    /// cover (`super::library_refs::optional_library_image`).
    pub fn check(
        title: &str,
        date: Option<NaiveDate>,
        pdf: &str,
        cover_image: Option<&str>,
        published: bool,
    ) -> Result<Self, FieldError> {
        let title = input::required_text(TITLE_FIELD, title, TITLE_MAX_CHARS)?;
        let date = date.ok_or_else(|| FieldError::new(DATE_FIELD, FieldRule::Required))?;
        let date = input::stored_day(DATE_FIELD, date)?;
        let pdf = library_refs::library_pdf(PDF_FIELD, pdf, PDF_FOLDER)?;
        let cover_image = library_refs::optional_library_image(COVER_IMAGE_FIELD, cover_image)?;
        Ok(Self {
            title,
            date,
            pdf,
            cover_image,
            published,
        })
    }

    /// The checked title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The Budapest midnight of the checked day, the value of the `date`
    /// column.
    #[must_use]
    pub const fn date(&self) -> DateTime<Utc> {
        self.date
    }

    /// The checked PDF path.
    #[must_use]
    pub const fn pdf(&self) -> &UploadsPath {
        &self.pdf
    }

    /// The checked cover path, or `None`.
    #[must_use]
    pub fn cover_image(&self) -> Option<&str> {
        self.cover_image.as_deref()
    }

    /// Whether the public site lists the issue.
    #[must_use]
    pub const fn published(&self) -> bool {
        self.published
    }

    /// Whether the save must read the PDF's file before it writes: always
    /// for a create, and for an update that picks another PDF than the
    /// stored one (the module documentation says why).
    ///
    /// - `stored`: the stored PDF's path of the issue that an update saves
    ///   over, `None` for a create.
    #[must_use]
    pub fn pdf_needs_check(&self, stored: Option<&str>) -> bool {
        stored != Some(self.pdf.as_str())
    }
}

/// Judges the first bytes of the PDF that a save picked: the PDF field's
/// refusal when the media library has no such file or its content is no PDF
/// (`super::library_refs::pdf_content`).
///
/// - `head`: the file's first `super::library_refs::PDF_HEAD_BYTES` bytes,
///   all of a shorter file, or `None` when the library has no regular file
///   at the path.
///
/// # Errors
///
/// [`FieldRule::MissingLibraryFile`] or [`FieldRule::NotPdf`] on
/// [`PDF_FIELD`].
pub fn check_pdf_file(head: Option<&[u8]>) -> Result<(), FieldError> {
    library_refs::pdf_content(PDF_FIELD, head)
}

/// The root-relative address of a file of an issue, `/storage/uploads/...`,
/// which the admin shows and opens (ADR 0015 §3, "Media URLs in the admin
/// API"): each segment of the stored path percent-encoded
/// (`super::storage_rules::library_file_url`).
///
/// - `stored`: the stored path, such as `uploads/diaktoll/2021osz.pdf`.
///
/// `None` for a stored value that is no path of the media library, which no
/// save writes; the admin then shows the file as missing rather than an
/// address that leads nowhere.
#[must_use]
pub fn file_src(stored: &str) -> Option<String> {
    UploadsPath::parse(stored)
        .ok()
        .filter(|path| path.segments().count() >= 2)
        .map(|path| library_file_url(&path))
}

/// The revision snapshot of an issue (ADR 0011 §4): its five editable fields
/// as stored after the save.
///
/// Version 1. Its audit columns are the revision's own `created_at` and
/// `created_by`, so they stay out. The date is the calendar day, as posts
/// store theirs: it is what a revert gives back to the form, and new tz data
/// cannot move it. The paths are media-library paths, not owned files, so no
/// purge reads them. The model builds the snapshot from the stored row
/// (`models::diaktoll_issues::Model::revision_snapshot`), never from the
/// request, so a revision is always the record as the database holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiaktollRevision {
    /// The issue's title.
    pub title: String,
    /// The issue's calendar day, `YYYY-MM-DD`.
    pub date: NaiveDate,
    /// The PDF's path in the media library.
    pub pdf: String,
    /// The cover image's path in the media library, or `None`.
    pub cover_image: Option<String>,
    /// Whether the public site lists the issue.
    pub published: bool,
}

impl RevisionSnapshot for DiaktollRevision {
    const ENTITY_TYPE: &'static str = "diaktoll_issues";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[
        TITLE_FIELD,
        DATE_FIELD,
        PDF_FIELD,
        COVER_IMAGE_FIELD,
        PUBLISHED_FIELD,
    ];
}

/// What the admin list of Diáktoll issues accepts (the shared list contract
/// of `super::list_query`).
///
/// - Sort fields: `title`, text in the Hungarian alphabet (ADR 0020 §4);
///   `date`, by the stored midnight, which orders the days as the calendar
///   does; `published`, so the hidden issues come together; and `id`, which
///   ra-core sorts on when a screen sets no sort of its own. The paths are
///   shown as links, not sorted on.
/// - Default order: by date, the latest first, as the public site lists the
///   issues (public-api.md §7.17), then by id descending (SHR-03).
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   title (SHR-04: the entity's text columns; the paths are file names, not
///   text an editor searches); and `trashed`, the „Lomtár” filter (ADR 0011
///   §8).
///
/// The field names are those of the issue DTO
/// (`dtos::admin::diaktoll::DiaktollIssueResponse`), because ra-core sorts
/// on a record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("title", "title"),
        SortKey::plain("date", "date"),
        SortKey::plain("published", "published"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "date",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["title"]),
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
        budapest::{self, CHRONO_TZ_LAST_CHANGE_YEAR},
        input::{char_count, trim},
        list_query::{
            Collation, FilterValue, ListQuery, ListQueryError, OrderTerm, TIE_BREAK, parse,
        },
        revision::{check_snapshot_type, read_snapshot, snapshot_object},
    };

    const PDF: &str = "uploads/diaktoll/ujsag_final_2021osz.pdf";
    const COVER: &str = "uploads/Pictures/diaktoll/2021osz.jpg";

    /// The calendar day `year-month-day`.
    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a day")
    }

    /// The checked input of a valid issue with `title`.
    fn valid(title: &str) -> Result<DiaktollInput, FieldError> {
        DiaktollInput::check(title, Some(day(2021, 11, 15)), PDF, Some(COVER), true)
    }

    /// The refusal of `field` for `rule`.
    fn refused(field: &'static str, rule: FieldRule) -> Result<DiaktollInput, FieldError> {
        Err(FieldError::new(field, rule))
    }

    #[test]
    fn an_issue_is_stored_trimmed_with_its_midnight_and_its_paths_as_sent() {
        let input = DiaktollInput::check(
            "  2021  ősz \n",
            Some(day(2021, 11, 15)),
            PDF,
            Some(COVER),
            true,
        )
        .expect("valid");
        assert_eq!(input.title(), "2021  ősz");
        // Winter time: 00:00 in Budapest is 23:00 UTC the day before.
        assert_eq!(
            input.date(),
            "2021-11-14T23:00:00Z"
                .parse::<DateTime<Utc>>()
                .expect("an instant")
        );
        assert_eq!(input.pdf().as_str(), PDF);
        assert_eq!(input.cover_image(), Some(COVER));
        assert!(input.published());
        // A summer-time day, no cover, not published.
        let summer =
            DiaktollInput::check("Tavasz", Some(day(2026, 5, 4)), PDF, None, false).expect("valid");
        assert_eq!(
            summer.date(),
            "2026-05-03T22:00:00Z"
                .parse::<DateTime<Utc>>()
                .expect("an instant")
        );
        assert_eq!(summer.cover_image(), None);
        assert!(!summer.published());
        // An empty cover is none.
        for empty in ["", " "] {
            assert_eq!(
                DiaktollInput::check("Tavasz", Some(day(2026, 5, 4)), PDF, Some(empty), false)
                    .map(|input| input.cover_image().map(str::to_owned)),
                Ok(None)
            );
        }
    }

    #[test]
    fn the_title_takes_one_to_two_hundred_fifty_five_characters() {
        let longest = "Ő".repeat(TITLE_MAX_CHARS);
        assert_eq!(
            valid(&longest).map(|input| input.title().to_owned()),
            Ok(longest.clone())
        );
        assert_eq!(
            valid(&format!("{longest}x")),
            refused(TITLE_FIELD, FieldRule::TooLong { max: 255 })
        );
        for empty in ["", "   ", "\u{feff}"] {
            assert_eq!(valid(empty), refused(TITLE_FIELD, FieldRule::Required));
        }
        assert_eq!(
            valid("20\u{0}21"),
            refused(TITLE_FIELD, FieldRule::InvalidCharacter)
        );
    }

    #[test]
    fn the_date_is_required_and_must_be_storable() {
        assert_eq!(
            DiaktollInput::check("Ősz", None, PDF, None, false),
            refused(DATE_FIELD, FieldRule::Required)
        );
        let after = day(CHRONO_TZ_LAST_CHANGE_YEAR + 1, 1, 1);
        assert_eq!(
            DiaktollInput::check("Ősz", Some(after), PDF, None, false),
            refused(
                DATE_FIELD,
                FieldRule::InvalidDay {
                    max_year: CHRONO_TZ_LAST_CHANGE_YEAR
                }
            )
        );
        let last = day(CHRONO_TZ_LAST_CHANGE_YEAR, 12, 31);
        assert!(DiaktollInput::check("Ősz", Some(last), PDF, None, false).is_ok());
    }

    #[test]
    fn the_pdf_is_a_pdf_of_the_diaktoll_folder() {
        for path in ["uploads/docs/a.pdf", "uploads/a.pdf"] {
            assert_eq!(
                DiaktollInput::check("Ősz", Some(day(2021, 1, 1)), path, None, false),
                refused(
                    PDF_FIELD,
                    FieldRule::OutsideLibraryFolder { folder: PDF_FOLDER }
                ),
                "{path}"
            );
        }
        for path in ["uploads/diaktoll/a.jpg", "/storage/uploads/diaktoll/a.pdf"] {
            assert_eq!(
                DiaktollInput::check("Ősz", Some(day(2021, 1, 1)), path, None, false),
                refused(PDF_FIELD, FieldRule::InvalidLibraryPdf),
                "{path}"
            );
        }
        assert_eq!(
            DiaktollInput::check("Ősz", Some(day(2021, 1, 1)), " ", None, false),
            refused(PDF_FIELD, FieldRule::Required)
        );
    }

    #[test]
    fn the_cover_is_an_image_of_the_library_or_none() {
        assert_eq!(
            DiaktollInput::check(
                "Ősz",
                Some(day(2021, 1, 1)),
                PDF,
                Some("uploads/diaktoll/a.pdf"),
                false
            ),
            refused(COVER_IMAGE_FIELD, FieldRule::InvalidLibraryImage)
        );
        assert_eq!(
            DiaktollInput::check(
                "Ősz",
                Some(day(2021, 1, 1)),
                PDF,
                Some("authors_images/a.jpg"),
                false
            ),
            refused(COVER_IMAGE_FIELD, FieldRule::InvalidLibraryImage)
        );
    }

    #[test]
    fn the_fields_are_checked_in_the_order_of_the_form() {
        // The envelope names one field: the first that the form shows.
        assert_eq!(
            DiaktollInput::check("", None, "", Some("x"), true),
            refused(TITLE_FIELD, FieldRule::Required)
        );
        assert_eq!(
            DiaktollInput::check("Ősz", None, "", Some("x"), true),
            refused(DATE_FIELD, FieldRule::Required)
        );
        assert_eq!(
            DiaktollInput::check("Ősz", Some(day(2021, 1, 1)), "", Some("x"), true),
            refused(PDF_FIELD, FieldRule::Required)
        );
        assert_eq!(
            DiaktollInput::check("Ősz", Some(day(2021, 1, 1)), PDF, Some("x"), true),
            refused(COVER_IMAGE_FIELD, FieldRule::InvalidLibraryImage)
        );
    }

    #[test]
    fn the_pdf_is_read_for_a_create_and_for_another_pdf_only() {
        let input = valid("Ősz").expect("valid");
        assert!(input.pdf_needs_check(None));
        assert!(input.pdf_needs_check(Some("uploads/diaktoll/regi.pdf")));
        // The same path, byte for byte, is the stored file: not read again.
        assert!(!input.pdf_needs_check(Some(PDF)));
        // Another spelling is another file.
        assert!(input.pdf_needs_check(Some(&PDF.to_uppercase())));
    }

    #[test]
    fn the_pdf_file_must_be_there_and_hold_a_pdf() {
        assert_eq!(check_pdf_file(Some(b"%PDF-1.4\n")), Ok(()));
        assert_eq!(
            check_pdf_file(Some(b"<html>")),
            Err(FieldError::new(PDF_FIELD, FieldRule::NotPdf))
        );
        assert_eq!(
            check_pdf_file(None),
            Err(FieldError::new(PDF_FIELD, FieldRule::MissingLibraryFile))
        );
    }

    #[test]
    fn a_file_is_shown_at_its_storage_address() {
        assert_eq!(
            file_src(PDF).as_deref(),
            Some("/storage/uploads/diaktoll/ujsag_final_2021osz.pdf")
        );
        assert_eq!(
            file_src("uploads/diaktoll/2021 ősz.pdf").as_deref(),
            Some("/storage/uploads/diaktoll/2021%20%C5%91sz.pdf")
        );
        for stored in ["", "uploads", "diaktoll/a.pdf", "uploads/../a.pdf"] {
            assert_eq!(file_src(stored), None, "{stored}");
        }
    }

    #[test]
    fn the_issue_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn issues_are_listed_by_date_the_latest_first_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!(query.page, 1);
        assert_eq!(query.per_page, 25);
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "date",
                    collation: Collation::Default,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
    }

    #[test]
    fn title_date_published_and_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("title", Collation::Hungarian),
            ("date", Collation::Default),
            ("published", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=ASC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Asc);
        }
        for field in [
            "pdf",
            "cover_image",
            "created_at",
            "deleted_at",
            "issueDate",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_ids_the_search_box_and_the_trash_filter_the_issues() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        let searched = parse(&LIST, Some("q=osz")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(searched.filters[0].key.kind.columns(), ["title"]);
        assert!(
            parse(&LIST, Some("trashed=true"))
                .expect("the trash")
                .in_trash()
        );
        for param in ["published", "pdf", "date", "deleted_at"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_the_five_fields() {
        check_snapshot_type::<DiaktollRevision>().expect("a valid snapshot type");
        assert_eq!(DiaktollRevision::ENTITY_TYPE, "diaktoll_issues");
        assert_eq!(DiaktollRevision::SCHEMA_VERSION, 1);
        assert!(DiaktollRevision::UPCASTS.is_empty());
        assert_eq!(DiaktollRevision::REFERENCES, []);
        assert_eq!(DiaktollRevision::RICH_TEXT_FIELDS, &[] as &[&str]);
        assert_eq!(DiaktollRevision::WALL_TIME_FIELDS, &[] as &[&str]);
        let revision = DiaktollRevision {
            title: "2021 ősz".to_owned(),
            date: day(2021, 11, 15),
            pdf: PDF.to_owned(),
            cover_image: None,
            published: true,
        };
        let stored = snapshot_object(&revision).expect("the allow-list");
        assert_eq!(
            Value::Object(stored.clone()),
            json!({
                "title": "2021 ősz",
                "date": "2021-11-15",
                "pdf": PDF,
                "cover_image": null,
                "published": true,
            })
        );
        assert_eq!(
            read_snapshot::<DiaktollRevision>(1, Value::Object(stored)),
            Ok(revision)
        );
    }

    /// Any day that backend3 stores.
    fn storable_day() -> impl Strategy<Value = NaiveDate> {
        (1984..=CHRONO_TZ_LAST_CHANGE_YEAR, 1u32..=12, 1u32..=28)
            .prop_map(|(year, month, day_of)| day(year, month, day_of))
    }

    proptest! {
        #[test]
        fn every_sort_of_the_issue_list_ends_on_the_id(
            field in proptest::sample::select(vec!["title", "date", "published", "id"]),
            descending in any::<bool>(),
            page in 1u32..1000,
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query: ListQuery = parse(
                &LIST,
                Some(&format!("sort={field}&order={order}&page={page}")),
            )
            .expect("accepted");
            prop_assert_eq!(query.page, page);
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }

        #[test]
        fn an_accepted_issue_holds_every_column_rule(
            title in any::<String>(),
            date in proptest::option::of(storable_day()),
            pdf in proptest::sample::select(vec![PDF, "uploads/docs/a.pdf", "", "uploads/diaktoll/b.PDF"]),
            cover in proptest::option::of(proptest::sample::select(vec![COVER, "", "x", "uploads/a.png"])),
            published in any::<bool>(),
        ) {
            if let Ok(input) = DiaktollInput::check(&title, date, pdf, cover, published) {
                prop_assert_eq!(input.title(), trim(&title));
                prop_assert!(!input.title().is_empty());
                prop_assert!(char_count(input.title()) <= TITLE_MAX_CHARS);
                prop_assert!(!input.title().contains('\0'));
                // The midnight CHECK holds: the stored instant is the day's
                // Budapest midnight.
                let date = date.expect("a date was accepted");
                prop_assert_eq!(budapest::midnight_to_date(input.date()), Ok(date));
                prop_assert!(budapest::is_budapest_midnight(input.date()));
                // The folder CHECKs hold.
                prop_assert!(input.pdf().as_str().starts_with("uploads/diaktoll/"));
                if let Some(cover) = input.cover_image() {
                    prop_assert!(cover.starts_with("uploads/"));
                }
                prop_assert_eq!(input.published(), published);
                // A stored issue checks again to itself.
                prop_assert_eq!(
                    DiaktollInput::check(
                        input.title(),
                        Some(date),
                        input.pdf().as_str(),
                        input.cover_image(),
                        input.published(),
                    ),
                    Ok(input.clone())
                );
            }
        }

        #[test]
        fn a_revision_of_any_issue_reads_back_as_itself(
            title in any::<String>(),
            date in storable_day(),
            pdf in any::<String>(),
            cover_image in proptest::option::of(any::<String>()),
            published in any::<bool>(),
        ) {
            let revision = DiaktollRevision { title, date, pdf, cover_image, published };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<DiaktollRevision>(1, Value::Object(stored)),
                Ok(revision)
            );
        }

        #[test]
        fn a_stored_file_is_shown_under_storage_or_not_at_all(stored in any::<String>()) {
            if let Some(src) = file_src(&stored) {
                prop_assert!(src.starts_with("/storage/uploads/"));
                prop_assert!(!src.contains(' '));
            }
        }

        #[test]
        fn the_pdf_is_read_exactly_when_it_is_not_the_stored_one(
            stored in proptest::option::of(proptest::sample::select(vec![PDF, "uploads/diaktoll/b.pdf"])),
        ) {
            let input = valid("Ősz").expect("valid");
            prop_assert_eq!(input.pdf_needs_check(stored), stored != Some(PDF));
        }
    }
}
