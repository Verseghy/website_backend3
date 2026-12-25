//! The pure rules of the `seed_release1` task (ADR 0019 §5, ADR 0142;
//! data-migration.md §13 item 7): its arguments, its seed file, when it may
//! run, how it tells its own rows from anybody else's, and its report.
//!
//! Release 1 gives the editors three kinds of content that the site had in
//! its code until now: the partner banners, the site settings and the
//! Diáktoll issues. The task puts today's values there once, right after the
//! cut-over import, so that the site looks the same after the change. The
//! values are the reviewed files of `data/seed/release1/`, which the image
//! ships ([`DEFAULT_SEED_DIR`]).
//!
//! # The seed file
//!
//! [`SEED_FILE`] is TOML, like the import's resolution file, and [`parse`]
//! refuses every key that it does not know:
//!
//! ```toml
//! version = 1
//!
//! [[banner]]                     # at least one, in the order of the home page
//! picture = "logo.png"           # a file beside the seed file
//! picture_sha256 = "<64 lower-case hex digits>"
//! alt = "Próba Alapítvány"
//! link = "/pages/proba"
//! height = 80                    # optional: without it, the picture's own
//! visible = true
//!
//! [site_settings]                # each text is optional
//! address = "1111 Mintaváros, Próba utca 1."
//! contact_email = "iskola@example.test"
//! footer_email = "honlap@example.test"
//! om_identifier = "123456"
//!
//! [[site_settings.phone]]        # in the order of the footer
//! number = "1/234-5678"
//! label = "Titkárság"            # optional
//!
//! [diaktoll]
//! title = "2021 ősz"
//! date = 2021-11-15
//! pdf = "uploads/diaktoll/szam.pdf"
//! cover_image = "uploads/a.png"  # optional
//! published = true
//! ```
//!
//! Every value then passes the check of an editor's save (`BannerInput`,
//! `SiteSettingsInput`, `DiaktollInput`), so the seed cannot store what the
//! admin would refuse. A picture is held to its SHA-256
//! ([`Picture::check_bytes`]), so the reviewed file is the stored one.
//!
//! # When it may run
//!
//! Only after the legacy import, in every environment ([`check_imported`]):
//! the activity log must hold the import's entry of **each** table that the
//! import writes ([`import_tables`]). `create_account` asks for any `import`
//! entry, and only outside the local environments. That is not enough here,
//! because this task writes `import` entries itself: an entry of its own must
//! never pass for the import's. The two sets of tables have none in common, so
//! the seed's entries prove nothing to this check, to the sitemap's or to the
//! orphan sweep's, and since they come after the import's, they never are the
//! first `import` entry that `create_account` and the media trash wait for.
//!
//! The report directory proves nothing about the database, but the seed's
//! report belongs beside the import's that it completes. The rehearsal has two
//! of them, so [`check_import_report`] takes only that of an `apply` run which
//! ended well.
//!
//! # Whose rows they are
//!
//! [`plan`] decides from what each table holds and from what the activity log
//! says about it:
//!
//! - **untouched**: no row, a trashed one included, and no entry. The seed
//!   writes.
//! - **the seed's**: exactly the seed's rows, in its order, and exactly one
//!   entry, the seed's own. There is nothing to write.
//! - **anything else** is an editor's work, or another seed's, and refuses.
//!
//! The rows alone could not tell. An editor who moved the banners left the
//! same texts, and one who deleted them all for good left an empty table that
//! the seed would fill again. The log can: every write of these tables
//! records its entry in the same transaction, and no entry is ever removed
//! (ADR 0011 §5). The rows are compared too, because the seed
//! file of a later release may hold other values than the one that wrote.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};

use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use toml::value::Datetime;

use super::{
    banners::{BannerInput, BannerRevision},
    diaktoll::{DiaktollInput, DiaktollRevision},
    import_mysql::{
        options::Mode,
        report::{self, Outcome},
        resolutions::FileDigest,
        target::IMPORT_TARGET_TABLES,
    },
    input::FieldError,
    media_paths::FileName,
    orphan_sweep::ImportGate,
    revision::RevisionSnapshot,
    site_settings::{PhoneDraft, SiteSettingsInput, SiteSettingsInputError, SiteSettingsRevision},
    task_arguments::repeated_key,
};

/// The task's name, as `backend3-cli task seed_release1` calls it and as it
/// locks under (ADR 0016 §4).
pub const TASK_NAME: &str = "seed_release1";

/// The argument that names the directory which gets the report: the one of
/// the import that the seed completes.
pub const REPORT: &str = "report";

/// The argument that names the directory of the seed files.
pub const SEED: &str = "seed";

/// Every argument the task takes.
const ARGUMENTS: [&str; 2] = [REPORT, SEED];

/// The directory of the seed files unless [`SEED`] names another one: the
/// image's copy of the repository's `data/seed/release1/` (ADR 0045).
pub const DEFAULT_SEED_DIR: &str = "/app/data/seed/release1";

/// How the task is called.
pub const USAGE: &str =
    "backend3-cli task seed_release1 report:<the import's report directory> [seed:<directory>]";

/// The seed file in its directory; the pictures lie beside it.
pub const SEED_FILE: &str = "seed.toml";

/// The largest seed file that the task reads: 64 KiB, some twenty times what
/// it needs. A larger one is a wrong path.
pub const MAX_SEED_BYTES: u64 = 64 * 1024;

/// The largest picture that the task reads: 1 MiB, about nine times the
/// largest of the three.
pub const MAX_PICTURE_BYTES: u64 = 1024 * 1024;

/// The media library's folder that gets the pictures, the seed's own, so
/// that no editor's file is in their way. It is an ordinary folder after
/// that.
pub const PICTURE_FOLDER: &str = "uploads/partnerbannerek";

/// The report's name in its directory. A file of the seed's own, never a part
/// of the import's `summary.json`: two reports of an import are compared
/// after it (`super::import_mysql::compare`), and a changed one would no
/// longer be what the import wrote (ADR 0142).
pub const REPORT_FILE: &str = "release1-seed.json";

/// The version of the report's shape, its member `report_format`.
const REPORT_FORMAT: u32 = 1;

/// The version of the seed file's schema, its key `version`.
const SCHEMA_VERSION: i64 = 1;

/// The tables that the seed writes, in the order in which it writes them.
pub const SEEDED_TABLES: [&str; 3] = [
    BannerRevision::ENTITY_TYPE,
    SiteSettingsRevision::ENTITY_TYPE,
    DiaktollRevision::ENTITY_TYPE,
];

/// The one release-1 table that gets nothing (ADR 0019 §5). It must hold no
/// row all the same: a notice is an editor's, who works here already then.
pub const NOTICES: &str = "notices";

/// What a run prints when another run of the task holds its lock.
pub const SKIPPED_RUN: &str = "seed_release1: another run holds the task lock, so this one did \
                               nothing and wrote no report. Run it again once the other has \
                               ended.\n";

/// The checked arguments of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedOptions {
    /// The directory that gets the report.
    pub report: PathBuf,
    /// The directory of the seed files.
    pub seed: PathBuf,
}

/// Why the task refused its arguments. The `Display` text is the message the
/// operator sees.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key that the task does not take.
    #[error(
        "{TASK_NAME} does not take the argument `{name}`; it takes `{REPORT}` and `{SEED}`, as in \
         {USAGE}. Nothing was written."
    )]
    Unknown {
        /// The key as given.
        name: String,
    },
    /// An argument was given more than once. Loco would keep only the last
    /// one, and a run must not rest on a guess.
    #[error(
        "{TASK_NAME} got the argument `{name}` more than once; give it once, as in {USAGE}. \
         Nothing was written."
    )]
    Repeated {
        /// The argument's name.
        name: &'static str,
    },
    /// An argument without a value, or no [`REPORT`].
    #[error(
        "{TASK_NAME} needs a directory in the argument `{name}`, as in {USAGE}. Nothing was \
         written."
    )]
    Missing {
        /// The argument's name.
        name: &'static str,
    },
    /// The report directory is inside the published media root.
    #[error(
        "{TASK_NAME}: the argument `{REPORT}` is {report}, inside settings.media.root ({root}), \
         which the media server publishes; give the import's report directory, which is private. \
         Nothing was written."
    )]
    ReportInsideMediaRoot {
        /// The report directory, resolved.
        report: String,
        /// The media root, resolved.
        root: String,
    },
}

impl SeedOptions {
    /// Parses and checks the task's arguments.
    ///
    /// - `arguments`: the `key:value` arguments as Loco hands them over
    ///   (`Vars::cli`), in which only the last of two equal keys is kept.
    /// - `given`: the same arguments as they were typed (`Vars::args`), from
    ///   which one given twice is told.
    ///
    /// # Errors
    ///
    /// The first problem: a key other than [`REPORT`] and [`SEED`], one of
    /// them given twice, one without a value, and a missing [`REPORT`].
    pub fn from_arguments(
        arguments: &BTreeMap<String, String>,
        given: &[String],
    ) -> Result<Self, ArgumentError> {
        if let Some(name) = arguments
            .keys()
            .find(|name| !ARGUMENTS.contains(&name.as_str()))
        {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        if let Some(name) = repeated_key(&ARGUMENTS, given) {
            return Err(ArgumentError::Repeated { name });
        }
        let directory = |name: &'static str, default: Option<&str>| match arguments
            .get(name)
            .map(String::as_str)
            .or(default)
        {
            None | Some("") => Err(ArgumentError::Missing { name }),
            Some(directory) => Ok(PathBuf::from(directory)),
        };
        Ok(Self {
            report: directory(REPORT, None)?,
            seed: directory(SEED, Some(DEFAULT_SEED_DIR))?,
        })
    }
}

/// Refuses a report directory that is the media root or lies below it: the
/// media server publishes that tree.
///
/// - `report`: the report directory, absolute and with every symbolic link
///   resolved.
/// - `root`: `settings.media.root` in the same form.
///
/// # Errors
///
/// [`ArgumentError::ReportInsideMediaRoot`].
pub fn check_report_outside_media_root(report: &Path, root: &Path) -> Result<(), ArgumentError> {
    if report.starts_with(root) {
        return Err(ArgumentError::ReportInsideMediaRoot {
            report: report.display().to_string(),
            root: root.display().to_string(),
        });
    }
    Ok(())
}

/// Why the `summary.json` in the report directory is not the one of the import
/// that the seed completes. No text shows a value of the file, which holds
/// draft content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImportReportError {
    /// The file is no report of `import_mysql` that this backend3 reads.
    #[error("is no report of {} that this backend3 reads", report::TASK_NAME)]
    NotAReport,
    /// The run that it is about was refused or failed, so it wrote nothing.
    #[error("is the report of an import that failed")]
    Failed,
    /// The run was a dry run, whose rows were rolled back.
    #[error("is the report of a dry run, which leaves no row in the database")]
    DryRun,
}

/// The members of the import's `summary.json` that [`check_import_report`]
/// reads. The other ones may be anything.
#[derive(Deserialize)]
struct ImportSummary {
    report_format: u32,
    task: String,
    outcome: String,
    arguments: ImportArguments,
}

/// The member `arguments` of [`ImportSummary`].
#[derive(Deserialize)]
struct ImportArguments {
    mode: String,
}

/// Checks that a `summary.json` is the report of an `apply` run of the import
/// that ended well, the only one that the seed's report belongs beside.
///
/// - `summary`: the content of the file.
///
/// It is a check of the argument, against a mix-up of the two directories of a
/// rehearsal, and no proof that the import has written to this database:
/// [`check_imported`] asks for that.
///
/// # Errors
///
/// [`ImportReportError`], the first that applies in the order of its variants.
pub fn check_import_report(summary: &[u8]) -> Result<(), ImportReportError> {
    // The parser's message could show a value of the file, so it is dropped.
    let read: ImportSummary =
        serde_json::from_slice(summary).map_err(|_| ImportReportError::NotAReport)?;
    let mode = Mode::from_argument(&read.arguments.mode)
        .filter(|_| read.task == report::TASK_NAME && read.report_format == report::REPORT_FORMAT)
        .ok_or(ImportReportError::NotAReport)?;
    if read.outcome != Outcome::Completed.as_str() {
        return Err(ImportReportError::Failed);
    }
    match mode {
        Mode::Apply => Ok(()),
        Mode::DryRun => Err(ImportReportError::DryRun),
    }
}

/// The picture of a banner, a file beside the seed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Its name, there and in [`PICTURE_FOLDER`].
    pub name: FileName,
    /// The SHA-256 that its content must have, 64 lower-case hex digits.
    sha256: String,
}

impl Picture {
    /// Checks that `bytes` are the reviewed picture's.
    ///
    /// - `bytes`: the content of the file beside the seed file.
    ///
    /// # Errors
    ///
    /// [`SeedError::PictureDiffers`] with both digests.
    pub fn check_bytes(&self, bytes: &[u8]) -> Result<(), SeedError> {
        let found = FileDigest::of(bytes).to_string();
        if found == self.sha256 {
            Ok(())
        } else {
            Err(SeedError::PictureDiffers {
                name: self.name.to_string(),
                expected: self.sha256.clone(),
                found,
            })
        }
    }
}

/// A partner banner of the seed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedBanner {
    /// The file to store as its image.
    pub picture: Picture,
    /// The checked fields, whose image is the picture in
    /// [`PICTURE_FOLDER`].
    pub input: BannerInput,
}

/// What a seed file holds, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    /// The partner banners, in the order of the home page; at least one.
    pub banners: Vec<SeedBanner>,
    /// The site settings.
    pub site_settings: SiteSettingsInput,
    /// The one Diáktoll issue.
    pub diaktoll: DiaktollInput,
    /// The issue's calendar day, which `diaktoll` holds as an instant.
    diaktoll_day: NaiveDate,
}

/// A row as [`Rows::of`] compares it: whether it is in the trash, and what its
/// revision would hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparedRow<S> {
    /// Whether the row is in the trash. The seed's never is.
    pub trashed: bool,
    /// The row's fields, as a revision holds them.
    pub fields: S,
}

/// The seed's row with `fields`.
fn seeded<S>(fields: S) -> ComparedRow<S> {
    ComparedRow {
        trashed: false,
        fields,
    }
}

impl Seed {
    /// The rows of `banners` that the seed leaves, in the order of their
    /// positions.
    #[must_use]
    pub fn banner_rows(&self) -> Vec<ComparedRow<BannerRevision>> {
        let fields = |input: &BannerInput| BannerRevision {
            image: input.image().to_owned(),
            alt: input.alt().to_owned(),
            link: input.link().to_owned(),
            height: input.height(),
            visible: input.visible(),
        };
        self.banners
            .iter()
            .map(|banner| seeded(fields(&banner.input)))
            .collect()
    }

    /// The row of `site_settings` that the seed leaves.
    #[must_use]
    pub fn settings_rows(&self) -> Vec<ComparedRow<SiteSettingsRevision>> {
        let input = &self.site_settings;
        vec![seeded(SiteSettingsRevision {
            address: input.address().map(str::to_owned),
            phones: input.phones().to_vec(),
            contact_email: input.contact_email().map(str::to_owned),
            footer_email: input.footer_email().map(str::to_owned),
            om_identifier: input.om_identifier().map(str::to_owned),
        })]
    }

    /// The row of `diaktoll_issues` that the seed leaves.
    #[must_use]
    pub fn issue_rows(&self) -> Vec<ComparedRow<DiaktollRevision>> {
        let input = &self.diaktoll;
        vec![seeded(DiaktollRevision {
            title: input.title().to_owned(),
            date: self.diaktoll_day,
            pdf: input.pdf().as_str().to_owned(),
            cover_image: input.cover_image().map(str::to_owned),
            published: input.published(),
        })]
    }

    /// How many rows the seed leaves in each of [`SEEDED_TABLES`], in that
    /// order.
    #[must_use]
    pub fn row_counts(&self) -> [(&'static str, usize); 3] {
        let [banners, settings, issues] = SEEDED_TABLES;
        [(banners, self.banners.len()), (settings, 1), (issues, 1)]
    }

    /// The report of a run that ended well: how many rows of the seed each
    /// table holds, and how many pictures the library does. Counts only.
    ///
    /// - `digest`: the digest of the seed file.
    ///
    /// It says what is there and not what this run did, so the run that wrote
    /// and one that found everything in place give the same bytes. The counts
    /// are the seed's own, because the task ends well only when it has found
    /// exactly the seed's rows in the tables ([`Plan::Nothing`]).
    #[must_use]
    pub fn report(&self, digest: FileDigest) -> String {
        let mut rows: Map<String, Value> = self
            .row_counts()
            .into_iter()
            .map(|(table, rows)| (table.to_owned(), json!(rows)))
            .collect();
        rows.insert(NOTICES.to_owned(), json!(0));
        let report = json!({
            "report_format": REPORT_FORMAT,
            "task": TASK_NAME,
            "seed_sha256": digest.to_string(),
            "rows": rows,
            "pictures": self.banners.len(),
        });
        format!("{report:#}\n")
    }
}

/// The `details` of the `import` entry about one of [`SEEDED_TABLES`]: which
/// task wrote it, from which seed file, and how many rows. Never a value of a
/// row (ADR 0011 §5).
///
/// - `digest`: the digest of the seed file.
/// - `rows`: how many rows the table got.
#[must_use]
pub fn entry_details(digest: FileDigest, rows: usize) -> Map<String, Value> {
    Map::from_iter([
        ("task".to_owned(), json!(TASK_NAME)),
        ("seed_sha256".to_owned(), json!(digest.to_string())),
        ("rows".to_owned(), json!(rows)),
    ])
}

/// The top level of a seed file as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSeed {
    version: i64,
    banner: Vec<RawBanner>,
    site_settings: RawSettings,
    diaktoll: RawIssue,
}

/// A `[[banner]]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBanner {
    picture: String,
    picture_sha256: String,
    alt: String,
    link: String,
    height: Option<i64>,
    visible: bool,
}

/// The `[site_settings]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSettings {
    address: Option<String>,
    contact_email: Option<String>,
    footer_email: Option<String>,
    om_identifier: Option<String>,
    #[serde(default)]
    phone: Vec<RawPhone>,
}

/// A `[[site_settings.phone]]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPhone {
    number: String,
    label: Option<String>,
}

/// The `[diaktoll]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIssue {
    title: String,
    date: Datetime,
    pdf: String,
    cover_image: Option<String>,
    published: bool,
}

/// Why a seed file, or a picture beside it, is refused. Every text names the
/// entry and the field; a banner is counted from 1.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SeedError {
    /// The text is no TOML, or lacks a key, has an unknown one or one of
    /// another type. The parser's message names the line.
    #[error("it does not have the form of a seed file: {0}")]
    Form(String),
    /// Another schema version.
    #[error("version is {0}, and this backend3 reads version {SCHEMA_VERSION}")]
    Version(i64),
    /// No `[[banner]]`.
    #[error("banner is an empty list; the seed has at least one partner banner")]
    NoBanner,
    /// A picture's name is not one that the media library keeps as it is.
    #[error(
        "banner {banner}, picture: {name:?} is no plain name of a JPEG, PNG, GIF or WebP file, \
         without a folder, that the media library would keep as it is written"
    )]
    PictureName {
        /// The banner.
        banner: usize,
        /// The name as written.
        name: String,
    },
    /// Two banners name one picture.
    #[error("banner {banner}, picture: an earlier banner has the picture {name:?} already")]
    PictureTwice {
        /// The later banner.
        banner: usize,
        /// The picture's name.
        name: String,
    },
    /// A digest that no SHA-256 is written as.
    #[error("banner {banner}, picture_sha256: it is not 64 lower-case hex digits")]
    DigestForm {
        /// The banner.
        banner: usize,
    },
    /// A picture's file does not have the content that was reviewed.
    #[error("the picture {name:?} has the SHA-256 {found}, and the seed file says {expected}")]
    PictureDiffers {
        /// The picture's name.
        name: String,
        /// The digest in the seed file.
        expected: String,
        /// The digest of the file.
        found: String,
    },
    /// A field of a banner breaks a rule of the banner form.
    #[error("banner {banner}: {error}")]
    Banner {
        /// The banner.
        banner: usize,
        /// The form's refusal.
        error: FieldError,
    },
    /// A field of the site settings breaks a rule of their form.
    #[error("site_settings: {0}")]
    SiteSettings(SiteSettingsInputError),
    /// The issue's date is no calendar day alone.
    #[error("diaktoll, date: {0} is not a day alone, such as 2021-11-15")]
    IssueDate(String),
    /// A field of the issue breaks a rule of its form.
    #[error("diaktoll: {0}")]
    Issue(FieldError),
}

/// Reads and checks the text of a seed file (module documentation, "The seed
/// file").
///
/// - `text`: the file's text, at most [`MAX_SEED_BYTES`].
///
/// # Errors
///
/// The first [`SeedError`]: of the form, the version, the banners in their
/// order, the settings, then the issue.
pub fn parse(text: &str) -> Result<Seed, SeedError> {
    let raw: RawSeed = toml::from_str(text).map_err(|error| SeedError::Form(error.to_string()))?;
    if raw.version != SCHEMA_VERSION {
        return Err(SeedError::Version(raw.version));
    }
    if raw.banner.is_empty() {
        return Err(SeedError::NoBanner);
    }
    let mut names = BTreeSet::new();
    let mut banners = Vec::with_capacity(raw.banner.len());
    for (index, raw) in raw.banner.iter().enumerate() {
        let banner = checked_banner(index + 1, raw)?;
        if !names.insert(raw.picture.as_str()) {
            return Err(SeedError::PictureTwice {
                banner: index + 1,
                name: raw.picture.clone(),
            });
        }
        banners.push(banner);
    }
    let settings = &raw.site_settings;
    let phones: Vec<PhoneDraft<'_>> = settings
        .phone
        .iter()
        .map(|phone| PhoneDraft {
            number: &phone.number,
            label: phone.label.as_deref(),
        })
        .collect();
    let site_settings = SiteSettingsInput::check(
        settings.address.as_deref(),
        &phones,
        settings.contact_email.as_deref(),
        settings.footer_email.as_deref(),
        settings.om_identifier.as_deref(),
    )
    .map_err(SeedError::SiteSettings)?;
    let issue = &raw.diaktoll;
    let diaktoll_day =
        calendar_day(&issue.date).ok_or_else(|| SeedError::IssueDate(issue.date.to_string()))?;
    let diaktoll = DiaktollInput::check(
        &issue.title,
        Some(diaktoll_day),
        &issue.pdf,
        issue.cover_image.as_deref(),
        issue.published,
    )
    .map_err(SeedError::Issue)?;
    Ok(Seed {
        banners,
        site_settings,
        diaktoll,
        diaktoll_day,
    })
}

/// One banner of the seed file, checked.
///
/// - `banner`: its place, from 1, for the refusal.
/// - `raw`: the banner as written.
fn checked_banner(banner: usize, raw: &RawBanner) -> Result<SeedBanner, SeedError> {
    // A name that the library would trim or write in NFC is refused: the file
    // beside the seed file has the name as written.
    let name = FileName::parse_image(&raw.picture)
        .ok()
        .filter(|name| name.as_str() == raw.picture)
        .ok_or_else(|| SeedError::PictureName {
            banner,
            name: raw.picture.clone(),
        })?;
    let is_digest = raw.picture_sha256.len() == 64
        && raw
            .picture_sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !is_digest {
        return Err(SeedError::DigestForm { banner });
    }
    let input = BannerInput::check(
        &format!("{PICTURE_FOLDER}/{name}"),
        &raw.alt,
        &raw.link,
        raw.height,
        raw.visible,
    )
    .map_err(|error| SeedError::Banner { banner, error })?;
    Ok(SeedBanner {
        picture: Picture {
            name,
            sha256: raw.picture_sha256.clone(),
        },
        input,
    })
}

/// The calendar day of a TOML date, or `None` for one with a time or an
/// offset, or for no day of the calendar.
fn calendar_day(date: &Datetime) -> Option<NaiveDate> {
    let Datetime {
        date: Some(day),
        time: None,
        offset: None,
    } = date
    else {
        return None;
    };
    NaiveDate::from_ymd_opt(day.year.into(), day.month.into(), day.day.into())
}

/// The tables whose `import` entry the legacy import writes, all of which the
/// task asks for: every table that the import writes, but the two history
/// tables, which hold the entries and the revisions of the others.
pub fn import_tables() -> impl Iterator<Item = &'static str> {
    IMPORT_TARGET_TABLES
        .into_iter()
        .filter(|table| !matches!(*table, "revisions" | "activity_log"))
}

/// Refuses a database into which the legacy import has not committed (module
/// documentation, "When it may run").
///
/// - `imported`: the tables whose `import` entry the activity log holds
///   (`models::activity_log::imported_tables`, asked for [`import_tables`]).
///
/// # Errors
///
/// [`Refusal::NotImported`] with every table that has none.
pub fn check_imported(imported: &BTreeSet<String>) -> Result<(), Refusal> {
    match ImportGate::of(import_tables(), imported) {
        ImportGate::Open => Ok(()),
        ImportGate::WaitsFor(tables) => Err(Refusal::NotImported(tables)),
    }
}

/// What one of [`SEEDED_TABLES`] holds, beside the seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rows {
    /// No row, not even a trashed one.
    None,
    /// Exactly the seed's rows, in its order.
    Seeds,
    /// Anything else.
    Others,
}

impl Rows {
    /// Compares the rows of a table with the seed's.
    ///
    /// - `stored`: every row of the table, the trashed ones included, in the
    ///   order in which the site shows them.
    /// - `seed`: the seed's rows of the table; at least one.
    #[must_use]
    pub fn of<S: PartialEq>(stored: &[ComparedRow<S>], seed: &[ComparedRow<S>]) -> Self {
        if stored.is_empty() {
            Self::None
        } else if stored == seed {
            Self::Seeds
        } else {
            Self::Others
        }
    }
}

/// What the task found about one of [`SEEDED_TABLES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// The table.
    pub table: &'static str,
    /// Its rows.
    pub rows: Rows,
    /// How many entries the activity log holds about the table and its
    /// records.
    pub entries: u64,
    /// Whether one of them is an `import` entry about the whole table, which
    /// for these tables only this task writes.
    pub seed_entry: bool,
}

/// What a run has to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// All three tables are untouched: write the seed.
    Write,
    /// All three hold the seed as it was written: write no row.
    Nothing,
}

/// Why the task refuses a database. Each text says what to do; it is written
/// before the first row and the first file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The legacy import has not committed here.
    #[error(
        "Refusing to run {TASK_NAME}: the legacy import has not run on this database (the \
         activity log holds no `import` entry about {tables}). The seed completes the import and \
         never comes before it (AGENTS.md, \"The pre-import invariant\"): run `import_mysql` with \
         `mode:apply` first. Nothing was written.",
        tables = Tables(.0)
    )]
    NotImported(Vec<&'static str>),
    /// A table holds what the seed did not write.
    #[error(
        "Refusing to run {TASK_NAME}: the table `{table}` holds something else than the seed's own \
         rows ({why}). The seed never writes over somebody's work; change the content in the admin \
         from now on. Nothing was written."
    )]
    NotTheSeeds {
        /// The table.
        table: &'static str,
        /// What told it.
        why: Foreign,
    },
    /// One table holds the seed and another one is untouched, which one
    /// transaction cannot leave behind.
    #[error(
        "Refusing to run {TASK_NAME}: the table `{seeded}` holds the seed and `{untouched}` does \
         not, although one transaction writes both. Find out what changed this database before you \
         go on. Nothing was written."
    )]
    Half {
        /// A table with the seed's rows.
        seeded: &'static str,
        /// An untouched one.
        untouched: &'static str,
    },
}

/// What told the task that a table is not as the seed left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foreign {
    /// The rows differ from the seed's.
    Rows,
    /// The rows are the seed's, but the log holds more than the seed's entry,
    /// or not that one.
    Entries,
    /// There is no row, but the log says that there were some.
    Emptied,
}

impl fmt::Display for Foreign {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Rows => {
                "a row, perhaps one in the trash, is not one of the seed file's, or their order is \
                 another"
            }
            Self::Entries => "the activity log holds changes of it that the seed did not make",
            Self::Emptied => {
                "it holds no row, but by the activity log it has had some, which somebody deleted"
            }
        })
    }
}

/// A list of tables in a message: `` `users`, `posts` ``.
struct Tables<'a>(&'a [&'static str]);

impl fmt::Display for Tables<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, table) in self.0.iter().enumerate() {
            let separator = if index == 0 { "" } else { ", " };
            write!(formatter, "{separator}`{table}`")?;
        }
        Ok(())
    }
}

/// Decides what a run writes, from what the tables hold (module
/// documentation, "Whose rows they are").
///
/// - `tables`: what was found about each of [`SEEDED_TABLES`], in that order.
/// - `notice_exists`: whether [`NOTICES`] holds a row.
///
/// # Errors
///
/// [`Refusal::NotTheSeeds`] for the first table that is neither untouched nor
/// the seed's, `notices` last; then [`Refusal::Half`].
pub fn plan(tables: &[Found; 3], notice_exists: bool) -> Result<Plan, Refusal> {
    let mut seeded = None;
    let mut untouched = None;
    for found in tables {
        let table = found.table;
        let why = match (found.rows, found.entries, found.seed_entry) {
            (Rows::None, 0, _) => {
                untouched = Some(table);
                continue;
            }
            (Rows::Seeds, 1, true) => {
                seeded = Some(table);
                continue;
            }
            (Rows::None, _, _) => Foreign::Emptied,
            (Rows::Seeds, _, _) => Foreign::Entries,
            (Rows::Others, _, _) => Foreign::Rows,
        };
        return Err(Refusal::NotTheSeeds { table, why });
    }
    if notice_exists {
        return Err(Refusal::NotTheSeeds {
            table: NOTICES,
            why: Foreign::Rows,
        });
    }
    match (seeded, untouched) {
        (Some(seeded), Some(untouched)) => Err(Refusal::Half { seeded, untouched }),
        (Some(_), None) => Ok(Plan::Nothing),
        (None, _) => Ok(Plan::Write),
    }
}

#[cfg(test)]
mod tests {
    use std::iter;

    use proptest::{
        collection::vec,
        option,
        prelude::*,
        sample::{Index, select, subsequence},
    };

    use super::*;
    use crate::domain::{
        banners::{ALT_FIELD, ALT_MAX_CHARS},
        diaktoll::PDF_FOLDER,
        input::FieldRule,
        sitemap,
    };

    /// An invented digest, in the form of a SHA-256.
    const LOGO_SHA256: &str = "e59ddf5d60a5d7d8e8b7a7e5e2e4e1d5b5d0b9f1a5c1c2ff9ae5b56a0d1b4b1f";

    /// A seed file with every field, whose values are invented.
    fn full() -> String {
        format!(
            r#"version = 1

[[banner]]
picture = "logo.png"
picture_sha256 = "{LOGO_SHA256}"
alt = "Próba Alapítvány"
link = "/pages/proba"
height = 80
visible = true

[[banner]]
picture = "masik.jpg"
picture_sha256 = "{LOGO_SHA256}"
alt = "Másik partner"
link = "https://partner.example"
visible = false

[site_settings]
address = "1111 Mintaváros, Próba utca 1."
contact_email = "iskola@example.test"
footer_email = "honlap@example.test"
om_identifier = "012345"

[[site_settings.phone]]
number = "1/234-5678"
label = "Titkárság"

[[site_settings.phone]]
number = "20/123-4567"

[diaktoll]
title = "2021 ősz"
date = 2021-11-15
pdf = "uploads/diaktoll/szam.pdf"
cover_image = "uploads/a.png"
published = true
"#
        )
    }

    /// [`full`] with `from`, which it holds once, replaced by `to`.
    fn changed(from: &str, to: &str) -> String {
        let text = full();
        assert_eq!(text.matches(from).count(), 1, "{from:?}");
        text.replace(from, to)
    }

    /// The arguments as Loco hands them over, in both forms.
    fn arguments(given: &[(&str, &str)]) -> (BTreeMap<String, String>, Vec<String>) {
        (
            given
                .iter()
                .map(|&(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            given
                .iter()
                .map(|(key, value)| format!("{key}:{value}"))
                .collect(),
        )
    }

    #[test]
    fn the_arguments_are_the_report_and_the_seed_s_directory_with_the_image_s_default() {
        let read = |given: &[(&str, &str)]| {
            let (cli, typed) = arguments(given);
            SeedOptions::from_arguments(&cli, &typed)
        };
        assert_eq!(
            read(&[("report", "/reports/1")]),
            Ok(SeedOptions {
                report: "/reports/1".into(),
                seed: DEFAULT_SEED_DIR.into()
            })
        );
        assert_eq!(
            read(&[("seed", "data/seed/release1"), ("report", "r")])
                .map(|options| (options.report, options.seed)),
            Ok(("r".into(), "data/seed/release1".into()))
        );
        let unknown = ArgumentError::Unknown {
            name: "storage_root".to_owned(),
        };
        assert_eq!(
            read(&[("report", "r"), ("storage_root", "/data")]),
            Err(unknown)
        );
        assert_eq!(
            read(&[("report", "a"), ("report", "b")]),
            Err(ArgumentError::Repeated { name: REPORT })
        );
        for (given, name) in [
            (&[][..], REPORT),
            (&[("report", "")], REPORT),
            (&[("report", "r"), ("seed", "")], SEED),
        ] {
            let error = read(given).expect_err(name);
            assert_eq!(error, ArgumentError::Missing { name });
            let message = error.to_string();
            assert!(message.contains(USAGE), "{message}");
            assert!(message.ends_with("Nothing was written."), "{message}");
        }
    }

    #[test]
    fn a_report_directory_in_the_published_tree_is_refused() {
        let root = Path::new("/data/app/public");
        for outside in ["/data/app/report", "/data/app/public-reports", "/data/app"] {
            assert_eq!(
                check_report_outside_media_root(Path::new(outside), root),
                Ok(()),
                "{outside}"
            );
        }
        for inside in ["/data/app/public", "/data/app/public/uploads/report"] {
            assert!(
                check_report_outside_media_root(Path::new(inside), root)
                    .is_err_and(|error| error.to_string().contains(inside)),
                "{inside}"
            );
        }
    }

    /// The `summary.json` of a run of the import, with the members that the
    /// check reads and one that it does not.
    fn summary(format: u32, task: &str, outcome: &str, mode: &str) -> Vec<u8> {
        json!({
            "report_format": format,
            "task": task,
            "outcome": outcome,
            "error": null,
            "arguments": { "mode": mode, "report": "/reports/1" },
            "tables": ["Titkos piszkozat"]
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn only_the_report_of_an_apply_run_that_ended_well_is_the_import_s() {
        assert_eq!(
            check_import_report(&summary(1, "import_mysql", "completed", "apply")),
            Ok(())
        );
        for (bytes, expected) in [
            (
                summary(1, "import_mysql", "completed", "dry-run"),
                ImportReportError::DryRun,
            ),
            (
                summary(1, "import_mysql", "failed", "apply"),
                ImportReportError::Failed,
            ),
            // The report of `content_normalize` has the same file name.
            (
                summary(1, "content_normalize", "completed", "apply"),
                ImportReportError::NotAReport,
            ),
            (
                summary(2, "import_mysql", "completed", "apply"),
                ImportReportError::NotAReport,
            ),
            (
                summary(1, "import_mysql", "completed", "Apply"),
                ImportReportError::NotAReport,
            ),
            (b"{}\n".to_vec(), ImportReportError::NotAReport),
            // Broken off, and no UTF-8.
            (
                b"{\"report_format\": 1".to_vec(),
                ImportReportError::NotAReport,
            ),
            (vec![0xff], ImportReportError::NotAReport),
        ] {
            assert_eq!(
                check_import_report(&bytes),
                Err(expected),
                "{}",
                String::from_utf8_lossy(&bytes)
            );
        }
    }

    #[test]
    fn a_full_file_gives_the_rows_as_their_revisions_hold_them() {
        let seed = parse(&full()).expect("a seed");
        assert_eq!(
            seed.banner_rows(),
            [
                seeded(BannerRevision {
                    image: "uploads/partnerbannerek/logo.png".to_owned(),
                    alt: "Próba Alapítvány".to_owned(),
                    link: "/pages/proba".to_owned(),
                    height: Some(80),
                    visible: true,
                }),
                seeded(BannerRevision {
                    image: "uploads/partnerbannerek/masik.jpg".to_owned(),
                    alt: "Másik partner".to_owned(),
                    link: "https://partner.example".to_owned(),
                    height: None,
                    visible: false,
                }),
            ]
        );
        let settings = &seed.settings_rows()[0].fields;
        assert_eq!(
            settings.address.as_deref(),
            Some("1111 Mintaváros, Próba utca 1.")
        );
        assert_eq!(
            settings.contact_email.as_deref(),
            Some("iskola@example.test")
        );
        assert_eq!(
            settings.footer_email.as_deref(),
            Some("honlap@example.test")
        );
        assert_eq!(settings.om_identifier.as_deref(), Some("012345"));
        assert_eq!(
            settings
                .phones
                .iter()
                .map(|phone| (phone.number.as_str(), phone.label.as_deref()))
                .collect::<Vec<_>>(),
            [("1/234-5678", Some("Titkárság")), ("20/123-4567", None)]
        );
        assert_eq!(
            seed.issue_rows(),
            [seeded(DiaktollRevision {
                title: "2021 ősz".to_owned(),
                date: NaiveDate::from_ymd_opt(2021, 11, 15).expect("a day"),
                pdf: "uploads/diaktoll/szam.pdf".to_owned(),
                cover_image: Some("uploads/a.png".to_owned()),
                published: true,
            })]
        );
        assert_eq!(
            seed.row_counts(),
            [("banners", 2), ("site_settings", 1), ("diaktoll_issues", 1)]
        );
    }

    #[test]
    fn what_is_optional_may_be_left_out() {
        let text = format!(
            "version = 1\n[site_settings]\n[diaktoll]\ntitle = \"a\"\ndate = 2021-11-15\npdf = \
             \"uploads/diaktoll/a.pdf\"\npublished = false\n[[banner]]\npicture = \
             \"a.png\"\npicture_sha256 = \"{LOGO_SHA256}\"\nalt = \"a\"\nlink = \"/\"\nvisible = \
             true\n"
        );
        let seed = parse(&text).expect("a seed");
        // An empty text is NULL, as a save of the settings form stores it.
        assert_eq!(
            seed.settings_rows(),
            [seeded(SiteSettingsRevision {
                address: None,
                phones: Vec::new(),
                contact_email: None,
                footer_email: None,
                om_identifier: None,
            })]
        );
        let empty = changed("\"honlap@example.test\"", "\" \"");
        let seed = parse(&empty).expect("a seed");
        assert_eq!(seed.settings_rows()[0].fields.footer_email, None);
    }

    #[test]
    fn a_text_of_another_form_is_refused_with_the_line_or_the_key() {
        for (text, word) in [
            ("version = ".to_owned(), "TOML parse error at line 1"),
            // An unknown key, at each level.
            (format!("{}\n[notice]\n", full()), "unknown field `notice`"),
            (
                changed("height = 80", "width = 80"),
                "unknown field `width`",
            ),
            (changed("address =", "adress ="), "unknown field `adress`"),
            (changed("label =", "lable ="), "unknown field `lable`"),
            (changed("cover_image =", "cover ="), "unknown field `cover`"),
            // A missing one, and one of another type.
            (
                changed("alt = \"Másik partner\"\n", ""),
                "missing field `alt`",
            ),
            (changed("version = 1\n", ""), "missing field `version`"),
            (changed("height = 80", "height = \"80\""), "invalid type"),
            (changed("height = 80", "height = 80.5"), "invalid type"),
            (
                changed("date = 2021-11-15", "date = \"2021-11-15\""),
                "date",
            ),
        ] {
            let error = parse(&text).expect_err(word);
            assert!(matches!(&error, SeedError::Form(_)), "{error:?}");
            assert!(error.to_string().contains(word), "{word}: {error}");
        }
    }

    #[test]
    fn each_rule_of_the_file_refuses_once_and_names_the_entry() {
        let field = |field, rule| FieldError::new(field, rule);
        let picture = |name: &str| SeedError::PictureName {
            banner: 1,
            name: name.to_owned(),
        };
        for (text, expected) in [
            (changed("version = 1", "version = 2"), SeedError::Version(2)),
            (
                changed("picture = \"masik.jpg\"", "picture = \"logo.png\""),
                SeedError::PictureTwice {
                    banner: 2,
                    name: "logo.png".to_owned(),
                },
            ),
            // The media library's own rules of a name, and a name that it
            // would change.
            (changed("logo.png", "../logo.png"), picture("../logo.png")),
            (changed("logo.png", ".logo.png"), picture(".logo.png")),
            (changed("logo.png", "logo.svg"), picture("logo.svg")),
            (changed("logo.png", " logo.png"), picture(" logo.png")),
            (
                changed(
                    "alt = \"Másik partner\"",
                    &format!("alt = \"{}\"", "a".repeat(ALT_MAX_CHARS + 1)),
                ),
                SeedError::Banner {
                    banner: 2,
                    error: field(ALT_FIELD, FieldRule::TooLong { max: ALT_MAX_CHARS }),
                },
            ),
            (
                changed("height = 80", "height = 0"),
                SeedError::Banner {
                    banner: 1,
                    error: field("height", FieldRule::OutOfRange { min: 1, max: 1000 }),
                },
            ),
            (
                changed("\"012345\"", "\"12345\""),
                SeedError::SiteSettings(SiteSettingsInputError::OmIdentifierInvalid),
            ),
            (
                changed("\"20/123-4567\"", "\"húsz\""),
                SeedError::SiteSettings(SiteSettingsInputError::PhoneNumberInvalid { index: 1 }),
            ),
            (
                changed("date = 2021-11-15", "date = 2021-11-15T10:00:00Z"),
                SeedError::IssueDate("2021-11-15T10:00:00Z".to_owned()),
            ),
            (
                changed("uploads/diaktoll/szam.pdf", "uploads/szam.pdf"),
                SeedError::Issue(field(
                    "pdf",
                    FieldRule::OutsideLibraryFolder { folder: PDF_FOLDER },
                )),
            ),
        ] {
            assert_eq!(parse(&text), Err(expected), "{text}");
        }
        for digest in [
            LOGO_SHA256[1..].to_owned(),
            LOGO_SHA256.to_uppercase(),
            LOGO_SHA256.replacen('e', "g", 1),
        ] {
            let text = full().replacen(LOGO_SHA256, &digest, 1);
            assert_eq!(parse(&text), Err(SeedError::DigestForm { banner: 1 }));
        }
        let none = full();
        let (_, rest) = none.split_once("[site_settings]").expect("the settings");
        let none = format!("version = 1\nbanner = []\n[site_settings]{rest}");
        assert_eq!(parse(&none), Err(SeedError::NoBanner));
    }

    #[test]
    fn a_picture_is_the_file_that_was_reviewed() {
        let picture = Picture {
            name: FileName::parse_image("logo.png").expect("a name"),
            sha256: FileDigest::of(b"logo").to_string(),
        };
        assert_eq!(picture.check_bytes(b"logo"), Ok(()));
        let error = picture.check_bytes(b"logo ").expect_err("another file");
        let message = error.to_string();
        for part in [
            "logo.png",
            picture.sha256.as_str(),
            &FileDigest::of(b"logo ").to_string(),
        ] {
            assert!(message.contains(part), "{part} in {message}");
        }
    }

    #[test]
    fn the_report_and_the_entries_hold_counts_and_no_value() {
        let seed = parse(&full()).expect("a seed");
        let digest = FileDigest::of(b"seed");
        let report: Value = serde_json::from_str(&seed.report(digest)).expect("JSON");
        assert_eq!(
            report,
            json!({
                "report_format": 1,
                "task": "seed_release1",
                "seed_sha256": digest.to_string(),
                "rows": {
                    "banners": 2,
                    "site_settings": 1,
                    "diaktoll_issues": 1,
                    "notices": 0
                },
                "pictures": 2
            })
        );
        assert!(seed.report(digest).ends_with("}\n"));
        assert_eq!(
            Value::Object(entry_details(digest, 2)),
            json!({"task": "seed_release1", "seed_sha256": digest.to_string(), "rows": 2})
        );
    }

    /// ADR 0136 and ADR 0142: neither the seed's own `import` entries nor what
    /// it asks for touch another task's guard.
    #[test]
    fn the_seed_s_tables_are_none_that_the_import_or_the_sitemap_s_guard_asks_about() {
        let asked: BTreeSet<&str> = import_tables().collect();
        assert_eq!(asked.len(), IMPORT_TARGET_TABLES.len() - 2);
        for table in SEEDED_TABLES.into_iter().chain([NOTICES]) {
            assert!(!asked.contains(table), "{table}");
            assert!(!sitemap::LISTED_TABLES.contains(&table), "{table}");
        }
        for table in sitemap::LISTED_TABLES {
            assert!(asked.contains(table), "{table}");
        }
    }

    #[test]
    fn the_import_must_have_written_every_table() {
        let all: BTreeSet<String> = import_tables().map(str::to_owned).collect();
        assert_eq!(check_imported(&all), Ok(()));
        for missing in import_tables() {
            let mut imported = all.clone();
            imported.remove(missing);
            let refusal = check_imported(&imported).expect_err(missing);
            assert_eq!(refusal, Refusal::NotImported(vec![missing]));
        }
        // The seed's own entries are no proof of the import.
        let own = BTreeSet::from(SEEDED_TABLES.map(str::to_owned));
        let refusal = check_imported(&own).expect_err("no import").to_string();
        for part in [
            "`users`, `user_roles`",
            "`menu_items`",
            "Nothing was written.",
        ] {
            assert!(refusal.contains(part), "{part} in {refusal}");
        }
    }

    /// What a table looks like when the seed has written it.
    const SEED_THERE: (Rows, u64, bool) = (Rows::Seeds, 1, true);

    /// What it looks like before.
    const UNTOUCHED: (Rows, u64, bool) = (Rows::None, 0, false);

    /// The three tables with these states.
    fn found(states: [(Rows, u64, bool); 3]) -> [Found; 3] {
        let mut tables = SEEDED_TABLES.into_iter();
        states.map(|(rows, entries, seed_entry)| Found {
            table: tables.next().expect("three tables"),
            rows,
            entries,
            seed_entry,
        })
    }

    #[test]
    fn only_untouched_tables_are_written_and_only_the_seed_s_are_left_alone() {
        assert_eq!(plan(&found([UNTOUCHED; 3]), false), Ok(Plan::Write));
        assert_eq!(plan(&found([SEED_THERE; 3]), false), Ok(Plan::Nothing));
        for (state, why) in [
            ((Rows::Others, 1, true), Foreign::Rows),
            ((Rows::Others, 0, false), Foreign::Rows),
            // Moved, or changed and changed back.
            ((Rows::Seeds, 2, true), Foreign::Entries),
            // The seed's texts, typed by an editor.
            ((Rows::Seeds, 1, false), Foreign::Entries),
            ((Rows::Seeds, 0, false), Foreign::Entries),
            // Deleted for good.
            ((Rows::None, 3, true), Foreign::Emptied),
            ((Rows::None, 2, false), Foreign::Emptied),
        ] {
            for (index, table) in SEEDED_TABLES.into_iter().enumerate() {
                for others in [SEED_THERE, UNTOUCHED] {
                    let mut states = [others; 3];
                    states[index] = state;
                    let refusal = plan(&found(states), false).expect_err(table);
                    assert_eq!(refusal, Refusal::NotTheSeeds { table, why });
                    let message = refusal.to_string();
                    assert!(message.contains(&format!("`{table}`")), "{message}");
                    assert!(message.ends_with("Nothing was written."), "{message}");
                }
            }
        }
        // A notice, whatever the others hold.
        for others in [SEED_THERE, UNTOUCHED] {
            assert_eq!(
                plan(&found([others; 3]), true),
                Err(Refusal::NotTheSeeds {
                    table: NOTICES,
                    why: Foreign::Rows
                })
            );
        }
        // One transaction writes all three, so a half is nobody's doing that
        // the task knows.
        assert_eq!(
            plan(&found([SEED_THERE, UNTOUCHED, SEED_THERE]), false),
            Err(Refusal::Half {
                seeded: "diaktoll_issues",
                untouched: "site_settings"
            })
        );
    }

    #[test]
    fn rows_are_the_seed_s_only_all_together_in_order_and_out_of_the_trash() {
        let row = |fields: &'static str| seeded(fields);
        let seed = [row("a"), row("b")];
        assert_eq!(Rows::of(&[], &seed), Rows::None);
        assert_eq!(Rows::of(&seed, &seed), Rows::Seeds);
        let trashed = ComparedRow {
            trashed: true,
            fields: "b",
        };
        for others in [
            vec![row("a")],
            vec![row("b"), row("a")],
            vec![row("a"), row("b"), row("c")],
            vec![row("a"), trashed.clone()],
            vec![trashed],
        ] {
            assert_eq!(Rows::of(&others, &seed), Rows::Others, "{others:?}");
        }
    }

    /// Any state of a table.
    fn any_state() -> impl Strategy<Value = (Rows, u64, bool)> {
        (
            prop_oneof![Just(Rows::None), Just(Rows::Seeds), Just(Rows::Others)],
            0_u64..4,
            any::<bool>(),
        )
    }

    proptest! {
        /// Any text is a seed or refused, and never a panic.
        #[test]
        fn any_text_is_read_or_refused(text in any::<String>()) {
            let _ = parse(&text);
        }

        /// Whatever a banner's texts are, a file that is accepted keeps them
        /// as the banner form would.
        #[test]
        fn a_banner_of_the_file_is_what_the_form_makes_of_it(
            alt in ".{0,40}",
            height in -5_i64..1100,
        ) {
            let text = changed("height = 80", &format!("height = {height}"));
            let quoted = toml::Value::String(alt.clone()).to_string();
            let text = text.replace("\"Próba Alapítvány\"", &quoted);
            let form = BannerInput::check(
                "uploads/partnerbannerek/logo.png",
                &alt,
                "/pages/proba",
                Some(height),
                true,
            );
            match (parse(&text), form) {
                (Ok(seed), Ok(form)) => prop_assert_eq!(&seed.banners[0].input, &form),
                (Err(error), Err(form)) => {
                    prop_assert_eq!(error, SeedError::Banner { banner: 1, error: form });
                }
                (read, form) => prop_assert!(false, "{:?} and {:?}", read, form),
            }
        }

        /// The task writes only into three untouched tables, and calls the
        /// seed there only when all three hold it and nothing else happened.
        #[test]
        fn nothing_but_the_two_known_states_passes(
            states in [any_state(), any_state(), any_state()],
            notice in any::<bool>(),
        ) {
            let untouched = |(rows, entries, _): (Rows, u64, bool)| {
                rows == Rows::None && entries == 0
            };
            let expected = if notice {
                None
            } else if states.into_iter().all(untouched) {
                Some(Plan::Write)
            } else if states.into_iter().all(|state| state == SEED_THERE) {
                Some(Plan::Nothing)
            } else {
                None
            };
            prop_assert_eq!(plan(&found(states), notice).ok(), expected);
        }

        /// An argument that the task does not know is refused by its name.
        #[test]
        fn an_unknown_argument_is_refused_by_its_name(name in "[a-z_]{1,12}") {
            prop_assume!(!ARGUMENTS.contains(&name.as_str()));
            let (cli, typed) = arguments(&[(REPORT, "r"), (&name, "x")]);
            prop_assert_eq!(
                SeedOptions::from_arguments(&cli, &typed),
                Err(ArgumentError::Unknown { name })
            );
        }

        /// A report directory is refused exactly when it is the media root or
        /// lies below it, however alike the names are.
        #[test]
        fn a_report_is_refused_exactly_when_it_lies_in_the_media_root(
            root in vec("[a-c]{1,2}", 1..3),
            report in vec("[a-c]{1,2}", 1..5),
        ) {
            let inside = report.len() >= root.len() && report[..root.len()] == root[..];
            let checked = check_report_outside_media_root(
                Path::new(&format!("/{}", report.join("/"))),
                Path::new(&format!("/{}", root.join("/"))),
            );
            prop_assert_eq!(checked.is_err(), inside);
        }

        /// One wrong member is enough to refuse a report, and any bytes are
        /// taken or refused without a panic.
        #[test]
        fn a_report_is_the_import_s_exactly_when_every_member_is_right(
            format in 0_u32..3,
            task in select(vec!["import_mysql", "content_normalize", ""]),
            outcome in select(vec!["completed", "failed", ""]),
            mode in select(vec!["apply", "dry-run", ""]),
            bytes in vec(any::<u8>(), 0..64),
        ) {
            let right = (format, task, outcome, mode) == (1, "import_mysql", "completed", "apply");
            let checked = check_import_report(&summary(format, task, outcome, mode));
            prop_assert_eq!(checked.is_ok(), right);
            prop_assert_eq!(check_import_report(&bytes), Err(ImportReportError::NotAReport));
        }

        /// A picture is taken exactly when its content is the reviewed one.
        #[test]
        fn a_picture_passes_exactly_with_the_reviewed_bytes(
            reviewed in vec(any::<u8>(), 0..64),
            other in vec(any::<u8>(), 0..64),
        ) {
            let picture = Picture {
                name: FileName::parse_image("logo.png").expect("a name"),
                sha256: FileDigest::of(&reviewed).to_string(),
            };
            prop_assert_eq!(picture.check_bytes(&reviewed), Ok(()));
            prop_assert_eq!(picture.check_bytes(&other).is_ok(), other == reviewed);
        }

        /// The import has run exactly when every one of its tables has an
        /// entry, whatever else has one, and a refusal names those that lack
        /// it, all of them and no other.
        #[test]
        fn the_seed_may_run_exactly_when_every_table_was_imported(
            imported in subsequence(import_tables().collect::<Vec<_>>(), 0..=import_tables().count()),
            all in any::<bool>(),
            own in subsequence(SEEDED_TABLES.to_vec(), 0..=3),
        ) {
            // A random part is seldom the whole.
            let imported = if all { import_tables().collect() } else { imported };
            let missing: Vec<_> =
                import_tables().filter(|table| !imported.contains(table)).collect();
            let entries = imported.into_iter().chain(own).map(str::to_owned).collect();
            let expected = if missing.is_empty() {
                Ok(())
            } else {
                Err(Refusal::NotImported(missing))
            };
            prop_assert_eq!(check_imported(&entries), expected);
        }

        /// The rows of a table are the seed's until one of them is trashed,
        /// changed, gone, added or in another place.
        #[test]
        fn any_one_change_makes_the_rows_somebody_else_s(
            seed in vec(0_u8..4, 1..6),
            change in 0_usize..5,
            at in any::<Index>(),
        ) {
            let seed: Vec<_> = seed.into_iter().map(seeded).collect();
            prop_assert_eq!(Rows::of(&[], &seed), Rows::None);
            prop_assert_eq!(Rows::of(&seed.clone(), &seed), Rows::Seeds);
            let at = at.index(seed.len());
            let mut stored = seed.clone();
            match change {
                0 => stored[at].trashed = true,
                1 => stored[at].fields += 1,
                2 => drop(stored.remove(at)),
                3 => stored.insert(at, seeded(9)),
                _ => stored.rotate_left(at),
            }
            // Turning a list by nothing, or one of equal rows, changes nothing.
            let expected = if stored.is_empty() {
                Rows::None
            } else if change == 4 && stored == seed {
                Rows::Seeds
            } else {
                Rows::Others
            };
            prop_assert_eq!(Rows::of(&stored, &seed), expected);
        }

        /// The rows, the counts, the entries and the report of any seed agree
        /// with its file, and neither an entry nor the report shows a text of
        /// it. Each text here starts with a letter that no key has.
        #[test]
        fn the_rows_and_the_counts_are_the_file_s_and_no_text_leaves_it(
            alts in vec("Ő[a-záéű]{1,20}", 1..6),
            address in option::of("Ű[a-záéű]{1,20}"),
            phones in vec("1/[0-9]{3}-[0-9]{4}", 0..4),
            title in "Ű[a-záéű]{1,20}",
            (month, day) in (1_u32..=12, 1_u32..=28),
            published in any::<bool>(),
        ) {
            let banners = alts.iter().enumerate().map(|(index, alt)| {
                format!(
                    "[[banner]]\npicture = \"{index}.png\"\npicture_sha256 = \
                     \"{LOGO_SHA256}\"\nalt = \"{alt}\"\nlink = \"/\"\nvisible = {published}\n"
                )
            });
            let settings = address
                .iter()
                .map(|address| format!("address = \"{address}\"\n"))
                .chain(phones.iter().map(|phone| {
                    format!("[[site_settings.phone]]\nnumber = \"{phone}\"\n")
                }));
            let issue = format!(
                "[diaktoll]\ntitle = \"{title}\"\ndate = 2021-{month:02}-{day:02}\npdf = \
                 \"uploads/diaktoll/a.pdf\"\npublished = {published}\n"
            );
            let text: String = iter::once("version = 1\n".to_owned())
                .chain(banners)
                .chain(iter::once("[site_settings]\n".to_owned()))
                .chain(settings)
                .chain(iter::once(issue))
                .collect();
            let seed = parse(&text).expect("a seed");

            let banners = seed.banner_rows();
            let found: Vec<_> = banners.iter().map(|row| row.fields.alt.as_str()).collect();
            prop_assert_eq!(&found, &alts);
            for (index, row) in banners.iter().enumerate() {
                prop_assert!(!row.trashed);
                prop_assert_eq!(&row.fields.image, &format!("{PICTURE_FOLDER}/{index}.png"));
            }
            let settings = seed.settings_rows();
            prop_assert_eq!(&settings[0].fields.address, &address);
            let numbers: Vec<_> =
                settings[0].fields.phones.iter().map(|phone| phone.number.as_str()).collect();
            prop_assert_eq!(&numbers, &phones);
            let issues = seed.issue_rows();
            prop_assert_eq!(&issues[0].fields.title, &title);
            prop_assert_eq!(
                Some(issues[0].fields.date),
                NaiveDate::from_ymd_opt(2021, month, day)
            );
            let counts = [banners.len(), settings.len(), issues.len()];
            prop_assert_eq!(seed.row_counts().map(|(_, rows)| rows), counts);

            let digest = FileDigest::of(text.as_bytes());
            let report = seed.report(digest);
            let read: Value = serde_json::from_str(&report).expect("JSON");
            prop_assert_eq!(&read["pictures"], &json!(alts.len()));
            prop_assert_eq!(&read["rows"][NOTICES], &json!(0));
            let mut public = report;
            for (table, rows) in seed.row_counts() {
                prop_assert_eq!(&read["rows"][table], &json!(rows));
                let entry = entry_details(digest, rows);
                prop_assert_eq!(&entry["rows"], &json!(rows));
                prop_assert_eq!(&entry["seed_sha256"], &read["seed_sha256"]);
                public += &Value::Object(entry).to_string();
            }
            // Every text of the file has one of these two, and a phone number
            // a slash.
            prop_assert!(!public.contains(['Ő', 'Ű', '/']), "{}", public);
        }
    }
}
