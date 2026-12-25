//! The Shapes part of the report (docs/design/data-migration.md §11.3, ADR
//! 0019 §2): how often each data shape that production is known to hold
//! occurs in the source of this run, which rows took a fallback branch of a
//! transform, and which hold a value of a form that §6 does not describe.
//!
//! **Why.** The tests write one fixture for every known shape (the table of
//! ADR 0019 §2, [`ShapeClass`]). A rehearsal of a later dump has to show that
//! the table still describes the data: a count that jumps, a fallback branch
//! that a row takes for the first time, or a value of a new form is a shape
//! that no fixture may cover.
//!
//! **The known shapes** ([`ShapeClass`]). Every row of the table can be
//! counted from the legacy rows and bodies, so none is left out. The variants,
//! [`ShapeClass::ALL`] and the `match` that gives each its counter keep the
//! compiler watching: a class without a counter does not compile, and a test
//! compares the enum with the table of the ADR, words included. The counts of
//! the bodies come from what the normaliser reports of each body
//! ([`NormaliseReport`]) and not from a second pass over it, but for two
//! which it does not count: the named character references, which only the
//! source text has, and the images over the 700 px of the content column.
//!
//! **The fallback branches** ([`Fallback`]) are listed with the legacy ids. They
//! are no problems: each is a rule of §5 or §6. Beside them stand two kinds of
//! value that §5.3 and §6.7 describe the legacy data without and that are
//! imported all the same: a plain text with an HTML character reference, which
//! nothing decodes, and a canteen day on a weekend or before the first one. The
//! accounts are counted only (§11.3, "What the digests give away").
//!
//! **An unknown shape** ([`UnknownShape`]) is a problem: `apply` stops before
//! the first table, and a dry run lists every one and fails at its end (ADR
//! 0047). Most forms of §5 and §6 are held by the code that reads or imports
//! the value, which refuses the row or the run itself: a value that cannot be
//! read ([`super::values`]), a gallery, a preview token, a title or a colour of
//! another form ([`super::posts`]), a page's `extras`, `template` or
//! `deleted_at` ([`super::pages`]), a hash, a role or a grant
//! ([`super::accounts`]), the menu ([`super::menu_items`]), and a text over a
//! length, which is imported and listed ([`super::tables::Exemption`]). A
//! second detector for these would only say everything twice. The one form of
//! §6 that nothing else refuses or lists is that of a post's index image, because
//! V7 accepts any name whose file is there. So that is what
//! [`ShapesPart::new`] looks for.
//!
//! The part holds legacy ids, counts and fixed words, never a value of a row.
//! It is computed from the source alone, so two runs over one dump have the
//! same (V12).

use std::{collections::BTreeMap, fmt, num::NonZeroU32};

use chrono::{Datelike as _, Days, NaiveDate, NaiveDateTime, TimeDelta, Timelike as _, Weekday};

use super::{
    accounts::LegacyUser,
    authors::LegacyAuthor,
    canteen::{LegacyDay, LegacyDayDish, LegacyDish},
    colleagues::LegacyColleague,
    events::LegacyEvent,
    labels::{GroupedLabel, LegacyLabel, LegacyPostLabel},
    menu_items::Menu,
    options::CanteenAuditLocalBefore,
    pages::{self, LegacyPage, MenuLinks},
    post_dates::PostDay,
    posts::LegacyPost,
    resolutions::is_index_image_path,
};
use crate::domain::{
    budapest,
    colleagues::NAME_ORDER_PREFIX,
    input,
    media_rules::ImageExtension,
    normalise::{self, NormaliseReport, Rule},
    rich_text::integrity::ContentEntity,
};

/// The width of the public site's content column, over which row 27 of the
/// table counts an image.
const CONTENT_COLUMN_PX: u32 = 700;

/// The named character references that a stored body can hold too, because the
/// serialiser writes them (data-migration.md §7.1 N0 and N8). Every other one
/// is decoded, which is the shape of row 1.
const KEPT_REFERENCES: [&str; 5] = ["amp", "lt", "gt", "nbsp", "quot"];

/// The first day of the legacy canteen data (data-migration.md §6.7).
const FIRST_CANTEEN_DAY: NaiveDate =
    NaiveDate::from_ymd_opt(2019, 4, 1).expect("2019-04-01 is a calendar date");

/// One row of the table of data shapes in ADR 0019 §2, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShapeClass {
    /// Row 1, counted per reference.
    NamedReferences,
    /// Row 2.
    PublishedWithoutContent,
    /// Row 3, drafts included.
    PostWithoutAuthor,
    /// Row 4.
    PublishedWithoutIndexImage,
    /// Row 5.
    ObjectGallery,
    /// Row 6, counted per gallery entry.
    GalleryFile,
    /// Row 7.
    DraftWithoutDate,
    /// Row 8: every post that the D1 rule finds, signed or not.
    EarlyDate,
    /// Row 9: a published post dated before one with a lower id.
    BackdatedPost,
    /// Row 10.
    UnpositionedMenuItem,
    /// Row 11: the item keeps its link, and only its `page_id` names no page.
    MissingMenuPage,
    /// Row 12, counted per date.
    SharedCanteenDate,
    /// Row 13.
    ShortCanteenDay,
    /// Row 14, counted per group, by the legacy collation as D8 groups them.
    SharedLabelName,
    /// Row 15.
    PlainPage,
    /// Row 16: no live item links the page by its id or its path.
    UnlinkedPage,
    /// Row 17: a time with seconds, a day from 00:00 to 23:59, or a clock
    /// change between the start and the end.
    OddEventTime,
    /// Row 18: a day in a week 53, or in the week 1 after one.
    LongYearWeek,
    /// Row 19.
    DoctorName,
    /// Row 20.
    SeveralLabels,
    /// Row 21, counted per image.
    InlineImage,
    /// Row 22, counted per address or text, rewritten or not.
    DeadHost,
    /// Row 23, counted per embed.
    LegacyEmbed,
    /// Row 24, counted per table: every one with a width of its own.
    StretchedTable,
    /// Row 25, counted per image.
    FloatedImage,
    /// Row 26, counted per embed: the `YouTube` ones of row 23.
    YoutubeIframe,
    /// Row 27, counted per image whose markup declares its width.
    WideImage,
}

/// How often a shape occurs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShapeCount {
    /// The legacy rows that have it.
    pub rows: usize,
    /// The places in which they have it: the images of a body, the dates that
    /// canteen days share. As many as `rows` where a row has the shape once.
    pub occurrences: usize,
}

impl ShapeCount {
    /// The count of a shape that a row has once.
    fn once(rows: usize) -> Self {
        Self {
            rows,
            occurrences: rows,
        }
    }

    /// Adds one row with `occurrences`; a row without any is not counted.
    fn add(&mut self, occurrences: usize) {
        self.rows += usize::from(occurrences > 0);
        self.occurrences += occurrences;
    }

    /// The count over rows that each have it a number of times.
    fn per_row(rows: impl IntoIterator<Item = usize>) -> Self {
        let mut count = Self::default();
        for occurrences in rows {
            count.add(occurrences);
        }
        count
    }

    /// The rows whose key another row has too, and how many such keys there
    /// are.
    fn shared<K: Ord>(keys: impl IntoIterator<Item = K>) -> Self {
        let mut groups: BTreeMap<K, usize> = BTreeMap::new();
        for key in keys {
            *groups.entry(key).or_default() += 1;
        }
        let shared: Vec<usize> = groups.into_values().filter(|&rows| rows > 1).collect();
        Self {
            rows: shared.iter().sum(),
            occurrences: shared.len(),
        }
    }
}

/// The decoded legacy rows that the shapes are counted in, borrowed from the
/// steps that import them.
#[derive(Debug, Clone)]
pub struct LegacyRows<'a> {
    /// `posts_data`.
    pub posts: Vec<&'a LegacyPost>,
    /// `posts_pivot_labels_data`.
    pub post_labels: &'a [LegacyPostLabel],
    /// `posts_labels`.
    pub labels: &'a [LegacyLabel],
    /// The same labels, each with its group of equal names.
    pub label_groups: &'a [GroupedLabel],
    /// `posts_authors`.
    pub authors: &'a [LegacyAuthor],
    /// `canteen_menus`.
    pub dishes: &'a [LegacyDish],
    /// `canteen_data`.
    pub days: &'a [LegacyDay],
    /// `canteen_pivot_menus_data`.
    pub day_dishes: &'a [LegacyDayDish],
    /// `events_data`.
    pub events: &'a [LegacyEvent],
    /// `colleagues_data`.
    pub colleagues: &'a [LegacyColleague],
    /// `pages`.
    pub pages: &'a [LegacyPage],
    /// What the live items of the legacy menu link to.
    pub menu_links: &'a MenuLinks,
    /// `menu_items`.
    pub menu: &'a Menu,
    /// `users`.
    pub users: &'a [LegacyUser],
    /// Which canteen audit values are Budapest wall times (§5.2).
    pub canteen_audit_local_before: CanteenAuditLocalBefore,
}

/// Where a shape is counted.
enum Counter {
    /// In the decoded rows.
    Rows(fn(&LegacyRows<'_>) -> ShapeCount),
    /// In the text of a legacy body, per body.
    Source(fn(&str) -> usize),
    /// In what the normaliser made of a body, per body.
    Normalised(fn(NormalisedBody<'_>) -> usize),
}

impl ShapeClass {
    /// Every class, in the order of the table.
    pub const ALL: [Self; 27] = [
        Self::NamedReferences,
        Self::PublishedWithoutContent,
        Self::PostWithoutAuthor,
        Self::PublishedWithoutIndexImage,
        Self::ObjectGallery,
        Self::GalleryFile,
        Self::DraftWithoutDate,
        Self::EarlyDate,
        Self::BackdatedPost,
        Self::UnpositionedMenuItem,
        Self::MissingMenuPage,
        Self::SharedCanteenDate,
        Self::ShortCanteenDay,
        Self::SharedLabelName,
        Self::PlainPage,
        Self::UnlinkedPage,
        Self::OddEventTime,
        Self::LongYearWeek,
        Self::DoctorName,
        Self::SeveralLabels,
        Self::InlineImage,
        Self::DeadHost,
        Self::LegacyEmbed,
        Self::StretchedTable,
        Self::FloatedImage,
        Self::YoutubeIframe,
        Self::WideImage,
    ];

    /// The class's row number in the table of ADR 0019 §2.
    #[must_use]
    pub const fn number(self) -> usize {
        self as usize + 1
    }

    /// The shape in the words of the table of ADR 0019 §2.
    #[must_use]
    pub const fn shape(self) -> &'static str {
        match self {
            Self::NamedReferences => "Rich-text bodies with HTML named entities in text nodes",
            Self::PublishedWithoutContent => "Published post with NULL content",
            Self::PostWithoutAuthor => "Post without an author",
            Self::PublishedWithoutIndexImage => "Published post without an index image",
            Self::ObjectGallery => "Gallery stored as a JSON object, not an array",
            Self::GalleryFile => "Gallery entries that are not images",
            Self::DraftWithoutDate => "Draft with a NULL date or the `1970-01-01` sentinel",
            Self::EarlyDate => "Posts dated one day early",
            Self::BackdatedPost => "Posts whose date order differs from their id order",
            Self::UnpositionedMenuItem => "Menu items without a position",
            Self::MissingMenuPage => "Internal-link menu items that reference a missing page",
            Self::SharedCanteenDate => "Two canteen days on one date",
            Self::ShortCanteenDay => "Canteen day with fewer than 2 dishes",
            Self::SharedLabelName => "Label names that differ only by case or accents",
            Self::PlainPage => "Pages with one template and an all-null `extras`",
            Self::UnlinkedPage => "Pages linked from no menu item",
            Self::OddEventTime => {
                "Event times in Budapest wall time, including odd seconds, all-day 00:00-23:59 \
                 spans and a DST change"
            }
            Self::LongYearWeek => "Canteen weeks at a year boundary in a 53-week year",
            Self::DoctorName => "Colleague names that start with \"Dr. \"",
            Self::SeveralLabels => "Post with several labels",
            Self::InlineImage => "Base64 images inside bodies",
            Self::DeadHost => "Links to the retired backend host",
            Self::LegacyEmbed => "Legacy embeds",
            Self::StretchedTable => "Tables stretched to a fixed 1000 px",
            Self::FloatedImage => "Floated images",
            Self::YoutubeIframe => "YouTube iframes with fixed legacy sizes",
            Self::WideImage => "Images wider than 700 px",
        }
    }

    /// Whether the shape is counted in the bodies, whose counts come with the
    /// posts and the pages, and not before the first table as the others.
    #[must_use]
    pub const fn is_of_bodies(self) -> bool {
        !matches!(self.counter(), Counter::Rows(_))
    }

    /// How the class is counted. No wildcard: a new class does not compile
    /// without its counter.
    const fn counter(self) -> Counter {
        match self {
            Self::NamedReferences => Counter::Source(named_references),
            Self::PublishedWithoutContent => Counter::Rows(|rows| {
                posts_where(rows, |post| post.published && post.content.is_none())
            }),
            Self::PostWithoutAuthor => {
                Counter::Rows(|rows| posts_where(rows, |post| post.author_id.is_none()))
            }
            Self::PublishedWithoutIndexImage => Counter::Rows(|rows| {
                posts_where(rows, |post| post.published && post.index_image.is_none())
            }),
            Self::ObjectGallery => {
                Counter::Rows(|rows| posts_where(rows, |post| post.images.is_object()))
            }
            Self::GalleryFile => Counter::Rows(|rows| {
                ShapeCount::per_row(rows.posts.iter().map(|post| gallery_files(post)))
            }),
            Self::DraftWithoutDate => Counter::Rows(|rows| {
                posts_where(rows, |post| {
                    !post.published && (post.date.is_none() || PostDay::from(post).has_sentinel())
                })
            }),
            Self::EarlyDate => Counter::Rows(|rows| {
                posts_where(rows, |post| PostDay::from(post).early_day().is_some())
            }),
            Self::BackdatedPost => Counter::Rows(backdated_posts),
            Self::UnpositionedMenuItem => Counter::Rows(|rows| {
                ShapeCount::once(count(rows.menu.items(), |item| item.lft.is_none()))
            }),
            Self::MissingMenuPage => Counter::Rows(|rows| {
                ShapeCount::once(count(rows.menu.items(), |item| item.drops_missing_page))
            }),
            Self::SharedCanteenDate => {
                Counter::Rows(|rows| ShapeCount::shared(rows.days.iter().map(|day| day.date)))
            }
            Self::ShortCanteenDay => Counter::Rows(short_days),
            Self::SharedLabelName => Counter::Rows(|rows| {
                ShapeCount::shared(rows.label_groups.iter().map(|label| label.group))
            }),
            Self::PlainPage => Counter::Rows(|rows| {
                ShapeCount::once(count(rows.pages, |page| {
                    page.template == pages::TEMPLATE && page.has_empty_extras()
                }))
            }),
            Self::UnlinkedPage => Counter::Rows(|rows| {
                ShapeCount::once(count(rows.pages, |page| !rows.menu_links.reach(page)))
            }),
            Self::OddEventTime => {
                Counter::Rows(|rows| ShapeCount::once(count(rows.events, has_odd_time)))
            }
            Self::LongYearWeek => Counter::Rows(|rows| {
                ShapeCount::once(count(rows.days, |day| is_at_long_year_end(day.date)))
            }),
            Self::DoctorName => Counter::Rows(|rows| {
                ShapeCount::once(count(rows.colleagues, |colleague| {
                    colleague
                        .name
                        .as_deref()
                        .is_some_and(|name| name.starts_with(NAME_ORDER_PREFIX))
                }))
            }),
            Self::SeveralLabels => Counter::Rows(|rows| {
                let posts = ShapeCount::shared(rows.post_labels.iter().map(|link| link.post_id));
                // The rows here are the posts, not their links.
                ShapeCount::once(posts.occurrences)
            }),
            Self::InlineImage => Counter::Normalised(|body| {
                body.hits(&[Rule::InlineImageExtracted, Rule::InlinePixelRemoved])
            }),
            Self::DeadHost => Counter::Normalised(|body| {
                let kept = body.report.dead_host_kept();
                body.hits(&[Rule::DeadHostLinkRewritten])
                    + kept.iter().map(|kept| kept.count).sum::<usize>()
            }),
            Self::LegacyEmbed => Counter::Normalised(|body| {
                body.hits(&[
                    Rule::OembedToYoutube,
                    Rule::OembedToPadlet,
                    Rule::OembedToLink,
                    Rule::YoutubeIframeShaped,
                    Rule::PadletIframeShaped,
                    Rule::IframeToLink,
                ])
            }),
            Self::StretchedTable => {
                Counter::Normalised(|body| body.hits(&[Rule::TableWidthDropped]))
            }
            Self::FloatedImage => Counter::Normalised(|body| body.hits(&[Rule::ImageFloatRemoved])),
            Self::YoutubeIframe => Counter::Normalised(|body| {
                body.hits(&[Rule::OembedToYoutube, Rule::YoutubeIframeShaped])
            }),
            // N7 takes the width of an image over content-v1's bound away.
            Self::WideImage => Counter::Normalised(|body| {
                body.report.wide_images().len()
                    + normalise::images_wider_than(body.html, CONTENT_COLUMN_PX)
            }),
        }
    }
}

/// How many of `rows` meet `condition`.
fn count<T>(rows: &[T], condition: impl Fn(&T) -> bool) -> usize {
    rows.iter().filter(|row| condition(row)).count()
}

/// The posts that meet `condition`.
fn posts_where(rows: &LegacyRows<'_>, condition: impl Fn(&LegacyPost) -> bool) -> ShapeCount {
    ShapeCount::once(rows.posts.iter().filter(|post| condition(post)).count())
}

/// What stands between each `&` of `text` and the next `;`.
fn references(text: &str) -> impl Iterator<Item = &str> {
    text.split('&')
        .skip(1)
        .filter_map(|after| Some(after.split_once(';')?.0))
}

/// Whether `reference` has the form of a name: a letter, then letters and
/// digits. Whether HTML knows the name is not asked.
fn is_named(reference: &str) -> bool {
    reference.starts_with(|first: char| first.is_ascii_alphabetic())
        && reference.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Whether `reference` is a number, `#337` or `#x151`.
fn is_numeric(reference: &str) -> bool {
    let Some(number) = reference.strip_prefix('#') else {
        return false;
    };
    let (digits, radix) = number
        .strip_prefix(['x', 'X'])
        .map_or((number, 10), |digits| (digits, 16));
    !digits.is_empty() && digits.chars().all(|digit| digit.is_digit(radix))
}

/// The named character references of `source` that a stored body does not
/// hold ([`KEPT_REFERENCES`]).
fn named_references(source: &str) -> usize {
    references(source)
        .filter(|name| is_named(name) && !KEPT_REFERENCES.contains(name))
        .count()
}

/// Whether one of the plain `texts` holds a character reference, named or
/// numeric. Unlike a body, a plain text has no form in which one belongs, so
/// `&amp;` counts too.
fn has_reference<const N: usize>(texts: [Option<&str>; N]) -> bool {
    texts
        .into_iter()
        .flatten()
        .flat_map(references)
        .any(|reference| is_named(reference) || is_numeric(reference))
}

/// The entries of the post's gallery whose names are of no image.
fn gallery_files(post: &LegacyPost) -> usize {
    let is_file = |entry: &serde_json::Value| {
        entry
            .as_str()
            .is_some_and(|name| ImageExtension::from_file_name(name).is_err())
    };
    match &post.images {
        serde_json::Value::Array(entries) => entries.iter().filter(|&entry| is_file(entry)).count(),
        serde_json::Value::Object(entries) => {
            entries.values().filter(|&entry| is_file(entry)).count()
        }
        _ => 0,
    }
}

/// The published posts whose legacy date is before that of a published post
/// with a lower id.
fn backdated_posts(rows: &LegacyRows<'_>) -> ShapeCount {
    let dates: BTreeMap<NonZeroU32, NaiveDate> = rows
        .posts
        .iter()
        .filter(|post| post.published)
        .filter_map(|post| Some((post.id, post.date?)))
        .collect();
    let mut latest = NaiveDate::MIN;
    let mut backdated = 0;
    for date in dates.into_values() {
        backdated += usize::from(date < latest);
        latest = latest.max(date);
    }
    ShapeCount::once(backdated)
}

/// The canteen days with fewer than two links to a dish.
fn short_days(rows: &LegacyRows<'_>) -> ShapeCount {
    let mut dishes: BTreeMap<i64, usize> = BTreeMap::new();
    for link in rows.day_dishes {
        *dishes.entry(link.day_id).or_default() += 1;
    }
    ShapeCount::once(count(rows.days, |day| {
        dishes
            .get(&day.id.get().into())
            .is_none_or(|&dishes| dishes < 2)
    }))
}

/// Whether a time of the event has a shape of row 17.
fn has_odd_time(event: &LegacyEvent) -> bool {
    let (from, to) = (event.date_from, event.date_to);
    let is_at = |time: NaiveDateTime, hour, minute| time.hour() == hour && time.minute() == minute;
    from.second() != 0
        || to.second() != 0
        || (is_at(from, 0, 0) && is_at(to, 23, 59))
        || has_clock_change_between(from, to)
}

/// Whether the Budapest clock changed between the wall times `from` and `to`,
/// or skipped one of them.
fn has_clock_change_between(from: NaiveDateTime, to: NaiveDateTime) -> bool {
    match (
        budapest::wall_to_instant(from),
        budapest::wall_to_instant(to),
    ) {
        (Ok(start), Ok(end)) => end - start != to - from,
        _ => true,
    }
}

/// Whether `wall` is in the hour that the autumn change repeats, where the
/// import takes the first of the two instants (ADR 0010 point 6).
fn is_in_repeated_hour(wall: NaiveDateTime) -> bool {
    budapest::wall_to_instant(wall).is_ok_and(|first| {
        first
            .checked_add_signed(TimeDelta::hours(1))
            .is_some_and(|later| budapest::instant_to_wall(later) == Ok(wall))
    })
}

/// Whether `date` is in an ISO week 53, or in the week 1 right after one.
fn is_at_long_year_end(date: NaiveDate) -> bool {
    match date.iso_week().week() {
        53 => true,
        1 => date
            .checked_sub_days(Days::new(7))
            .is_some_and(|before| before.iso_week().week() == 53),
        _ => false,
    }
}

/// A fallback branch of a transform, or a value that §5 or §6 describes the
/// legacy data without: a rule imports the row, and the report lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fallback {
    /// A post's blank description became NULL (§6.1).
    PostDescription,
    /// A post without a preview token got a new one (§6.1).
    PostPreviewToken,
    /// An author's blank introduction became NULL (§6.4).
    AuthorDescription,
    /// A blank text of a colleague became NULL (§6.5).
    ColleagueText,
    /// A canteen day on a weekend, or before the first day that §6.7 names.
    CanteenDay,
    /// A canteen day's audit value in the repeated autumn hour (§5.2).
    CanteenRepeatedHour,
    /// An event's blank description became NULL (§6.9).
    EventDescription,
    /// An event's start or end in the repeated autumn hour (§6.9).
    EventRepeatedHour,
    /// A page's blank name became no internal note (§6.10).
    PageName,
    /// A menu item without an audit value got `snapshot_at` (§5.2, §6.11).
    MenuTimes,
    /// A plain text holds an HTML character reference, which nothing decodes,
    /// because the legacy data has none (§5.3).
    Reference(PlainTexts),
    /// An account without an audit value got `snapshot_at` (§5.2, §6.12).
    UserTimes,
}

impl Fallback {
    /// Every branch, in the insert order of the posts to the menu, then the
    /// plain texts, and the accounts last.
    pub const ALL: [Self; 20] = [
        Self::PostDescription,
        Self::PostPreviewToken,
        Self::AuthorDescription,
        Self::ColleagueText,
        Self::CanteenDay,
        Self::CanteenRepeatedHour,
        Self::EventDescription,
        Self::EventRepeatedHour,
        Self::PageName,
        Self::MenuTimes,
        Self::Reference(PlainTexts::Posts),
        Self::Reference(PlainTexts::Labels),
        Self::Reference(PlainTexts::Authors),
        Self::Reference(PlainTexts::Colleagues),
        Self::Reference(PlainTexts::Dishes),
        Self::Reference(PlainTexts::Events),
        Self::Reference(PlainTexts::Pages),
        Self::Reference(PlainTexts::Menu),
        Self::Reference(PlainTexts::Users),
        Self::UserTimes,
    ];

    /// The legacy table of the rows.
    #[must_use]
    pub const fn table(self) -> &'static str {
        match self {
            Self::PostDescription | Self::PostPreviewToken => "posts_data",
            Self::AuthorDescription => "posts_authors",
            Self::ColleagueText => "colleagues_data",
            Self::CanteenDay | Self::CanteenRepeatedHour => "canteen_data",
            Self::EventDescription | Self::EventRepeatedHour => "events_data",
            Self::PageName => "pages",
            Self::MenuTimes => "menu_items",
            Self::Reference(texts) => texts.table(),
            Self::UserTimes => "users",
        }
    }

    /// What the rule did with the rows, in fixed words.
    #[must_use]
    pub const fn rule(self) -> &'static str {
        match self {
            Self::PostDescription | Self::AuthorDescription | Self::EventDescription => {
                "blank description became NULL"
            }
            Self::PostPreviewToken => "NULL previewToken became a new token",
            Self::ColleagueText => "blank jobs, subjects, roles or awards became NULL",
            Self::CanteenDay => "date on a weekend or before 2019-04-01, imported as it is",
            Self::CanteenRepeatedHour => {
                "created_at or updated_at in the repeated autumn hour, read as summer time"
            }
            Self::EventRepeatedHour => {
                "date_from or date_to in the repeated autumn hour, read as summer time"
            }
            Self::PageName => "blank name became no internal note",
            Self::MenuTimes | Self::UserTimes => "NULL created_at or updated_at became snapshot_at",
            Self::Reference(_) => "plain text with an HTML character reference, imported as it is",
        }
    }

    /// Whether the report counts the rows without their ids: those of the
    /// accounts (data-migration.md §11.3, "What the digests give away").
    #[must_use]
    pub const fn is_sealed(self) -> bool {
        matches!(self, Self::Reference(PlainTexts::Users) | Self::UserTimes)
    }

    /// The ids of the rows that took the branch, in the order of the source.
    fn rows(self, rows: &LegacyRows<'_>) -> Vec<NonZeroU32> {
        match self {
            Self::PostDescription => ids(
                rows.posts.iter().copied(),
                |post| post.id,
                |post| is_blank(post.description.as_deref()),
            ),
            Self::PostPreviewToken => ids(
                rows.posts.iter().copied(),
                |post| post.id,
                |post| post.preview_token.is_none(),
            ),
            Self::AuthorDescription => ids(
                rows.authors,
                |author| author.id,
                |author| is_blank(author.description.as_deref()),
            ),
            Self::ColleagueText => ids(
                rows.colleagues,
                |colleague| colleague.id,
                |colleague| {
                    [
                        &colleague.jobs,
                        &colleague.subjects,
                        &colleague.roles,
                        &colleague.awards,
                    ]
                    .into_iter()
                    .any(|text| is_blank(text.as_deref()))
                },
            ),
            Self::CanteenDay => ids(
                rows.days,
                |day| day.id,
                |day| {
                    matches!(day.date.weekday(), Weekday::Sat | Weekday::Sun)
                        || day.date < FIRST_CANTEEN_DAY
                },
            ),
            Self::CanteenRepeatedHour => ids(
                rows.days,
                |day| day.id,
                |day| {
                    [day.created_at, day.updated_at].into_iter().any(|value| {
                        rows.canteen_audit_local_before.is_wall_time(value)
                            && is_in_repeated_hour(value)
                    })
                },
            ),
            Self::EventDescription => ids(
                rows.events,
                |event| event.id,
                |event| is_blank(event.description.as_deref()),
            ),
            Self::EventRepeatedHour => ids(
                rows.events,
                |event| event.id,
                |event| {
                    [event.date_from, event.date_to]
                        .into_iter()
                        .any(is_in_repeated_hour)
                },
            ),
            Self::PageName => ids(
                rows.pages,
                |page| page.id,
                |page| is_blank(Some(&page.name)),
            ),
            Self::MenuTimes => ids(
                rows.menu.items(),
                |item| item.id,
                |item| item.created_at.is_none() || item.updated_at.is_none(),
            ),
            Self::UserTimes => ids(
                rows.users,
                |user| user.id,
                |user| user.created_at.is_none() || user.updated_at.is_none(),
            ),
            Self::Reference(texts) => texts.with_reference(rows),
        }
    }
}

/// The plain texts of one legacy table, in which a [`Fallback::Reference`] is
/// looked for: the titles, descriptions, names and fields of a colleague, which
/// §5.3 copies verbatim, never a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlainTexts {
    /// The title and the description of a post.
    Posts,
    /// The name of a label.
    Labels,
    /// The name and the introduction of an author.
    Authors,
    /// The name, jobs, subjects, roles and awards of a colleague.
    Colleagues,
    /// The name of a dish.
    Dishes,
    /// The title and the description of an event.
    Events,
    /// The title and the name of a page.
    Pages,
    /// The name of a menu item.
    Menu,
    /// The name of an account.
    Users,
}

impl PlainTexts {
    /// The legacy table of the texts.
    #[must_use]
    pub const fn table(self) -> &'static str {
        match self {
            Self::Posts => "posts_data",
            Self::Labels => "posts_labels",
            Self::Authors => "posts_authors",
            Self::Colleagues => "colleagues_data",
            Self::Dishes => "canteen_menus",
            Self::Events => "events_data",
            Self::Pages => "pages",
            Self::Menu => "menu_items",
            Self::Users => "users",
        }
    }

    /// The ids of the rows with a character reference in one of the texts.
    fn with_reference(self, rows: &LegacyRows<'_>) -> Vec<NonZeroU32> {
        match self {
            Self::Posts => ids(
                rows.posts.iter().copied(),
                |post| post.id,
                |post| has_reference([Some(&post.title), post.description.as_deref()]),
            ),
            Self::Labels => ids(
                rows.labels,
                |label| label.id,
                |label| has_reference([Some(&label.name)]),
            ),
            Self::Authors => ids(
                rows.authors,
                |author| author.id,
                |author| has_reference([Some(&author.name), author.description.as_deref()]),
            ),
            Self::Colleagues => ids(
                rows.colleagues,
                |colleague| colleague.id,
                |colleague| {
                    has_reference([
                        colleague.name.as_deref(),
                        colleague.jobs.as_deref(),
                        colleague.subjects.as_deref(),
                        colleague.roles.as_deref(),
                        colleague.awards.as_deref(),
                    ])
                },
            ),
            Self::Dishes => ids(
                rows.dishes,
                |dish| dish.id,
                |dish| has_reference([Some(&dish.name)]),
            ),
            Self::Events => ids(
                rows.events,
                |event| event.id,
                |event| has_reference([Some(&event.title), event.description.as_deref()]),
            ),
            Self::Pages => ids(
                rows.pages,
                |page| page.id,
                |page| has_reference([Some(&page.title), Some(&page.name)]),
            ),
            Self::Menu => ids(
                rows.menu.items(),
                |item| item.id,
                |item| has_reference([Some(&item.name)]),
            ),
            Self::Users => ids(
                rows.users,
                |user| user.id,
                |user| has_reference([Some(&user.name)]),
            ),
        }
    }
}

/// The ids of the `rows` that meet `condition`, in their order.
fn ids<'r, T: 'r>(
    rows: impl IntoIterator<Item = &'r T>,
    id: impl Fn(&T) -> NonZeroU32,
    condition: impl Fn(&T) -> bool,
) -> Vec<NonZeroU32> {
    rows.into_iter()
        .filter(|row| condition(row))
        .map(id)
        .collect()
}

/// Whether `text` is there but says nothing, as every save reads it
/// ([`input::trim`]).
fn is_blank(text: Option<&str>) -> bool {
    text.is_some_and(|text| input::trim(text).is_empty())
}

/// The rows that took a [`Fallback`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackRows {
    /// The branch.
    pub fallback: Fallback,
    /// How many rows took it.
    pub rows: usize,
    /// Their legacy ids, or `None` for a branch whose rows are only counted
    /// ([`Fallback::is_sealed`]).
    pub ids: Option<Vec<NonZeroU32>>,
}

/// A row with a value of a form that data-migration.md §6 does not describe
/// and that no other rule refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownShape {
    /// The legacy table.
    pub table: &'static str,
    /// The row's legacy id.
    pub id: NonZeroU32,
    /// The legacy column.
    pub column: &'static str,
    /// The form that the value has not, in fixed words.
    pub form: &'static str,
}

impl UnknownShape {
    /// The post `id`, whose index image has another form than §6.1's.
    const fn of_index_image(id: NonZeroU32) -> Self {
        Self {
            table: "posts_data",
            id,
            column: "index_image",
            form: "a path index/<32 lower-case hexadecimal digits>.<extension>",
        }
    }
}

impl fmt::Display for UnknownShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} id {}: {} is not {}",
            self.table, self.id, self.column, self.form
        )
    }
}

/// What the normaliser made of a body.
#[derive(Debug, Clone, Copy)]
pub struct NormalisedBody<'a> {
    /// What it changed and found.
    pub report: &'a NormaliseReport,
    /// The body as the import stores it.
    pub html: &'a str,
}

impl NormalisedBody<'_> {
    /// How often `rules` changed the body, together.
    fn hits(self, rules: &[Rule]) -> usize {
        rules.iter().map(|&rule| self.report.count(rule)).sum()
    }
}

/// The Shapes part of one run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShapesPart {
    /// The counts so far; a class without a count has none.
    counts: BTreeMap<ShapeClass, ShapeCount>,
    /// The tables whose bodies are all counted.
    bodies_of: Vec<ContentEntity>,
    /// The rows that took a fallback branch, for every branch.
    fallbacks: Vec<FallbackRows>,
    /// The rows with an unknown shape.
    unknown: Vec<UnknownShape>,
}

impl ShapesPart {
    /// Counts the shapes of the rows, lists the rows that take a fallback
    /// branch and finds the unknown shapes. The bodies come later
    /// ([`Self::count_body`]).
    ///
    /// - `rows`: every decoded legacy row.
    #[must_use]
    pub fn new(rows: &LegacyRows<'_>) -> Self {
        let counts = ShapeClass::ALL
            .into_iter()
            .filter_map(|class| match class.counter() {
                Counter::Rows(count) => Some((class, count(rows))),
                Counter::Source(_) | Counter::Normalised(_) => None,
            })
            .collect();
        let fallbacks = Fallback::ALL
            .into_iter()
            .map(|fallback| {
                let ids = fallback.rows(rows);
                FallbackRows {
                    fallback,
                    rows: ids.len(),
                    ids: (!fallback.is_sealed()).then_some(ids),
                }
            })
            .collect();
        let unknown = ids(
            rows.posts.iter().copied(),
            |post| post.id,
            |post| {
                post.index_image
                    .as_deref()
                    .is_some_and(|path| !is_index_image_path(path))
            },
        )
        .into_iter()
        .map(UnknownShape::of_index_image)
        .collect();
        Self {
            counts,
            bodies_of: Vec::new(),
            fallbacks,
            unknown,
        }
    }

    /// Counts the shapes of one body and keeps nothing of it.
    ///
    /// - `source`: the legacy body.
    /// - `normalised`: what the normaliser made of it, or `None` for a body
    ///   that it refused, in which only the shapes of the source text are
    ///   counted.
    pub fn count_body(&mut self, source: &str, normalised: Option<NormalisedBody<'_>>) {
        for class in ShapeClass::ALL {
            let occurrences = match (class.counter(), normalised) {
                (Counter::Source(count), _) => count(source),
                (Counter::Normalised(count), Some(body)) => count(body),
                (Counter::Normalised(_), None) | (Counter::Rows(_), _) => continue,
            };
            self.counts.entry(class).or_default().add(occurrences);
        }
    }

    /// Says that every body of `table` is counted.
    ///
    /// - `table`: the table whose bodies the run has normalised.
    pub fn end_bodies(&mut self, table: ContentEntity) {
        self.bodies_of.push(table);
    }

    /// How often the shape `class` occurs, or `None` for a shape of the bodies
    /// when the run stopped before it had seen them all: half a count would
    /// look like a whole one.
    ///
    /// - `class`: the shape.
    #[must_use]
    pub fn count(&self, class: ShapeClass) -> Option<ShapeCount> {
        let has_all_bodies = ContentEntity::ALL
            .iter()
            .all(|table| self.bodies_of.contains(table));
        if class.is_of_bodies() && !has_all_bodies {
            return None;
        }
        Some(self.counts.get(&class).copied().unwrap_or_default())
    }

    /// The rows that took a fallback branch: one entry per [`Fallback`], in
    /// that order, also for a branch that no row took.
    #[must_use]
    pub fn fallbacks(&self) -> &[FallbackRows] {
        &self.fallbacks
    }

    /// The rows with an unknown shape.
    #[must_use]
    pub fn unknown(&self) -> &[UnknownShape] {
        &self.unknown
    }
}

/// What the tests of the report share.
#[cfg(test)]
pub(super) mod testing {
    use super::{
        ContentEntity, Fallback, FallbackRows, NonZeroU32, ShapeClass, ShapeCount, ShapesPart,
        UnknownShape,
    };

    /// The part of a run that counted every row and every body: each class is
    /// in as many rows as its number says, twice in each; the posts 20 and 21
    /// had a blank description, and two accounts no audit value.
    ///
    /// - `unknown`: the posts whose index image has another form.
    pub(crate) fn part(unknown: &[u32]) -> ShapesPart {
        let ids = |numbers: &[u32]| -> Vec<NonZeroU32> {
            numbers
                .iter()
                .map(|&number| NonZeroU32::new(number).expect("an id"))
                .collect()
        };
        ShapesPart {
            counts: ShapeClass::ALL
                .map(|class| {
                    let count = ShapeCount {
                        rows: class.number(),
                        occurrences: 2 * class.number(),
                    };
                    (class, count)
                })
                .into(),
            bodies_of: ContentEntity::ALL.to_vec(),
            fallbacks: Fallback::ALL
                .map(|fallback| {
                    let (rows, taken) = match fallback {
                        Fallback::UserTimes => (2, None),
                        Fallback::PostDescription => (2, Some(ids(&[20, 21]))),
                        _ => (0, Some(Vec::new())),
                    };
                    FallbackRows {
                        fallback,
                        rows,
                        ids: taken,
                    }
                })
                .to_vec(),
            unknown: ids(unknown)
                .into_iter()
                .map(UnknownShape::of_index_image)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::LazyLock};

    use chrono::{DateTime, NaiveTime, Utc};
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        import_mysql::{
            accounts::testing::user, menu_items::LegacyMenuItem, options::Mode, pages::MenuLink,
        },
        normalise::{InlineImageFolder, InlineImages, normalise_with_images},
        rich_text::{SanitizePolicy, Sanitizer},
    };

    static SANITIZER: LazyLock<Sanitizer> = LazyLock::new(|| {
        Sanitizer::new(SanitizePolicy::content_v1()).expect("content-v1 is a valid policy")
    });

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("an id")
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("RFC 3339")
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a day")
    }

    /// The wall time `text`, `YYYY-MM-DDTHH:MM:SS`.
    fn wall(text: &str) -> NaiveDateTime {
        text.parse().expect("a wall time")
    }

    /// The legacy rows of a test, of which it changes what it is about.
    struct Source {
        posts: Vec<LegacyPost>,
        post_labels: Vec<LegacyPostLabel>,
        labels: Vec<LegacyLabel>,
        label_groups: Vec<GroupedLabel>,
        authors: Vec<LegacyAuthor>,
        dishes: Vec<LegacyDish>,
        days: Vec<LegacyDay>,
        day_dishes: Vec<LegacyDayDish>,
        events: Vec<LegacyEvent>,
        colleagues: Vec<LegacyColleague>,
        pages: Vec<LegacyPage>,
        menu_links: MenuLinks,
        menu: Menu,
        users: Vec<LegacyUser>,
    }

    impl Source {
        /// A row in every table, none of which has a shape of the table but
        /// for the one page with its template and empty `extras`, or takes a
        /// fallback branch.
        fn plain() -> Self {
            let menu = [menu_item(4, None)];
            Self {
                posts: vec![post(3)],
                post_labels: vec![link(3, 1)],
                labels: vec![label(1, "Hírek")],
                label_groups: vec![grouped(1, 1), grouped(2, 2)],
                authors: vec![author(4)],
                dishes: vec![dish(1, "Gulyásleves")],
                days: vec![canteen_day(11, "2019-09-02")],
                day_dishes: vec![dish_of(11, 1), dish_of(11, 2)],
                events: vec![event(7, "2026-06-14T10:00:00", "2026-06-14T12:00:00")],
                colleagues: vec![colleague(9)],
                pages: vec![page(13)],
                menu_links: MenuLinks::new(&[MenuLink {
                    kind: Some("page_link".to_owned()),
                    link: None,
                    page_id: Some(13),
                    trashed: false,
                }]),
                menu: menu_of(&menu),
                users: vec![LegacyUser {
                    created_at: Some(instant("2021-07-01T10:00:00Z")),
                    updated_at: Some(instant("2022-07-01T10:00:00Z")),
                    ..user(5, "elek@example.test")
                }],
            }
        }

        fn shapes(&self) -> ShapesPart {
            ShapesPart::new(&LegacyRows {
                posts: self.posts.iter().collect(),
                post_labels: &self.post_labels,
                labels: &self.labels,
                label_groups: &self.label_groups,
                authors: &self.authors,
                dishes: &self.dishes,
                days: &self.days,
                day_dishes: &self.day_dishes,
                events: &self.events,
                colleagues: &self.colleagues,
                pages: &self.pages,
                menu_links: &self.menu_links,
                menu: &self.menu,
                users: &self.users,
                canteen_audit_local_before: CanteenAuditLocalBefore::default_cutoff(),
            })
        }
    }

    /// The published post `number` with every field set and an array of one
    /// image as its gallery, created after the D1 rule's last post.
    fn post(number: u32) -> LegacyPost {
        LegacyPost {
            id: id(number),
            title: "Kész".to_owned(),
            color: "#00aaFF".to_owned(),
            description: Some("Leírás".to_owned()),
            content: Some("<p>Szöveg</p>".to_owned()),
            index_image: Some(format!("index/{}.jpg", "0a".repeat(16))),
            author_id: Some(4),
            images: json!(["0123456789abcdef0123456789abcdef.png"]),
            date: Some(day("2023-01-15")),
            created_at: instant("2023-01-14T09:00:00Z"),
            updated_at: instant("2023-01-16T10:30:00Z"),
            featured: false,
            published: true,
            preview_token: Some("Ab3x9Z".to_owned()),
        }
    }

    fn link(post: i64, label: i64) -> LegacyPostLabel {
        LegacyPostLabel {
            label_id: label,
            post_id: post,
        }
    }

    fn label(number: u32, name: &str) -> LegacyLabel {
        LegacyLabel {
            id: id(number),
            name: name.to_owned(),
            color: "#111111".to_owned(),
        }
    }

    fn dish(number: u32, name: &str) -> LegacyDish {
        LegacyDish {
            id: id(number),
            name: name.to_owned(),
            course: 0,
            created_at: instant("2019-08-29T06:00:00Z"),
            updated_at: instant("2019-08-29T06:00:30Z"),
        }
    }

    fn grouped(number: u32, group: u32) -> GroupedLabel {
        GroupedLabel {
            id: id(number),
            group: id(group),
            posts: 0,
        }
    }

    fn author(number: u32) -> LegacyAuthor {
        LegacyAuthor {
            id: id(number),
            name: "Próba Író".to_owned(),
            description: None,
            image: None,
        }
    }

    fn canteen_day(number: u32, date: &str) -> LegacyDay {
        let date = day(date);
        let noon = date.and_time(NaiveTime::from_hms_opt(12, 0, 0).expect("noon"));
        LegacyDay {
            id: id(number),
            date,
            created_at: noon,
            updated_at: noon,
        }
    }

    fn dish_of(day: i64, dish: i64) -> LegacyDayDish {
        LegacyDayDish {
            day_id: day,
            dish_id: dish,
        }
    }

    fn event(number: u32, from: &str, to: &str) -> LegacyEvent {
        LegacyEvent {
            id: id(number),
            title: "Évzáró".to_owned(),
            description: Some("Leírás".to_owned()),
            color: "#444444".to_owned(),
            date_from: wall(from),
            date_to: wall(to),
            created_at: instant("2026-05-01T10:00:00Z"),
            updated_at: instant("2026-05-01T10:00:00Z"),
        }
    }

    fn colleague(number: u32) -> LegacyColleague {
        LegacyColleague {
            id: id(number),
            name: Some("Próba Tanár".to_owned()),
            jobs: Some("magyar".to_owned()),
            subjects: None,
            roles: None,
            awards: None,
            image: None,
            category: Some(1),
        }
    }

    fn page(number: u32) -> LegacyPage {
        LegacyPage {
            id: id(number),
            template: "page".to_owned(),
            name: "Házirend".to_owned(),
            title: "Házirend".to_owned(),
            slug: format!("hazirend-{number}"),
            content: "<p>Szöveg</p>".to_owned(),
            extras: json!({ "meta_title": null, "meta_keywords": null, "meta_description": null }),
            created_at: instant("2020-01-08T09:00:00Z"),
            updated_at: instant("2023-05-04T10:20:30Z"),
            deleted_at: None,
        }
    }

    /// The internal link `number` at the place `number`, or without one when
    /// `lft` says so.
    fn menu_item(number: u32, page_id: Option<i64>) -> LegacyMenuItem {
        LegacyMenuItem {
            id: id(number),
            name: "Próbapont".to_owned(),
            kind: Some("internal_link".to_owned()),
            link: Some("/proba".to_owned()),
            page_id,
            parent_id: None,
            lft: Some(number * 2),
            created_at: Some(instant("2020-01-08T09:00:00Z")),
            updated_at: Some(instant("2023-05-04T10:20:30Z")),
            deleted_at: None,
        }
    }

    /// The menu of `items` over a source whose only page is 13.
    fn menu_of(items: &[LegacyMenuItem]) -> Menu {
        Menu::new(items, &BTreeSet::from([13]), Mode::DryRun).expect("a menu")
    }

    /// The counts of the classes that the rows of `source` have.
    fn counted(source: &Source) -> Vec<(ShapeClass, usize, usize)> {
        let shapes = source.shapes();
        ShapeClass::ALL
            .into_iter()
            .filter(|class| !class.is_of_bodies())
            .map(|class| (class, shapes.count(class).expect("counted from the rows")))
            .filter(|(_, count)| count.rows > 0 || count.occurrences > 0)
            .map(|(class, count)| (class, count.rows, count.occurrences))
            .collect()
    }

    /// The fallback branches that a row of `source` takes, with their rows.
    fn taken(source: &Source) -> Vec<(Fallback, usize, Option<Vec<u32>>)> {
        source
            .shapes()
            .fallbacks()
            .iter()
            .filter(|branch| branch.rows > 0)
            .map(|branch| {
                let ids = branch.ids.as_ref();
                (
                    branch.fallback,
                    branch.rows,
                    ids.map(|ids| ids.iter().map(|id| id.get()).collect()),
                )
            })
            .collect()
    }

    /// ADR 0019, whose section 2 has the table of the data shapes.
    const ADR: &str = include_str!(
        "../../../docs/design/adr/0019-scope-parity-tracking-retired-features-release-1-additions.md"
    );

    /// The rows of the table in ADR 0019 §2: each number with its shape.
    fn adr_rows() -> Vec<(usize, &'static str)> {
        let (_, table) = ADR
            .split_once("\n| # | Shape seen in production |")
            .expect("the table of the data shapes");
        table
            .lines()
            .skip(2)
            .take_while(|line| line.starts_with('|'))
            .map(|line| {
                let mut cells = line.split('|').skip(1).map(str::trim);
                let number = cells.next().expect("a number").parse().expect("a number");
                (number, cells.next().expect("a shape"))
            })
            .collect()
    }

    /// The enum is the table of the ADR: a shape that is added there or
    /// reworded fails here until its counter follows.
    #[test]
    fn the_classes_are_the_rows_of_the_adrs_table() {
        let classes: Vec<(usize, &str)> = ShapeClass::ALL
            .into_iter()
            .map(|class| (class.number(), class.shape()))
            .collect();
        assert_eq!(classes, adr_rows());
    }

    #[test]
    fn plain_rows_have_only_the_shape_of_every_page() {
        let source = Source::plain();
        assert_eq!(counted(&source), [(ShapeClass::PlainPage, 1, 1)]);
        assert_eq!(taken(&source), []);
        assert_eq!(source.shapes().unknown(), []);
        // Every branch is in the part, so that a report tells one that no row
        // took from one that nobody looked for.
        let branches: Vec<Fallback> = source
            .shapes()
            .fallbacks()
            .iter()
            .map(|branch| branch.fallback)
            .collect();
        assert_eq!(branches, Fallback::ALL);
    }

    /// What a post is, the change that makes a plain one of it, and the
    /// classes that then count, with their rows and occurrences.
    type PostCase = (
        &'static str,
        fn(&mut LegacyPost),
        &'static [(ShapeClass, usize, usize)],
    );

    /// The shapes of the posts, each with a post beside it that is not one.
    #[test]
    fn the_shapes_of_the_posts_are_counted() {
        let cases: [PostCase; 13] = [
            (
                "no content",
                |post| post.content = None,
                &[(ShapeClass::PublishedWithoutContent, 1, 1)],
            ),
            (
                "a draft without content",
                |post| {
                    post.content = None;
                    post.published = false;
                },
                &[],
            ),
            (
                "no author",
                |post| post.author_id = None,
                &[(ShapeClass::PostWithoutAuthor, 1, 1)],
            ),
            (
                "a draft without an author",
                |post| {
                    post.author_id = None;
                    post.published = false;
                },
                &[(ShapeClass::PostWithoutAuthor, 1, 1)],
            ),
            (
                "no index image",
                |post| post.index_image = None,
                &[(ShapeClass::PublishedWithoutIndexImage, 1, 1)],
            ),
            (
                "a draft without an index image",
                |post| {
                    post.index_image = None;
                    post.published = false;
                },
                &[],
            ),
            (
                "an object gallery with two files",
                |post| post.images = json!({ "0": "a.pdf", "2": "b.docx", "5": "c.png" }),
                &[
                    (ShapeClass::ObjectGallery, 1, 1),
                    (ShapeClass::GalleryFile, 1, 2),
                ],
            ),
            (
                "a gallery that is no gallery",
                |post| post.images = Value::Null,
                &[],
            ),
            (
                "a draft without a date",
                |post| {
                    post.date = None;
                    post.published = false;
                },
                &[(ShapeClass::DraftWithoutDate, 1, 1)],
            ),
            (
                "a draft with the sentinel",
                |post| {
                    post.date = Some(day("1970-01-01"));
                    post.published = false;
                },
                &[(ShapeClass::DraftWithoutDate, 1, 1)],
            ),
            (
                "a published post with the sentinel",
                |post| post.date = Some(day("1970-01-01")),
                &[(ShapeClass::BackdatedPost, 1, 1)],
            ),
            (
                "an old post, which D1 finds",
                |post| {
                    post.created_at = instant("2019-05-03T08:15:00Z");
                    post.date = Some(day("2023-02-01"));
                },
                &[(ShapeClass::EarlyDate, 1, 1)],
            ),
            (
                "dated before the post with the lower id",
                |post| post.date = Some(day("2023-01-14")),
                &[(ShapeClass::BackdatedPost, 1, 1)],
            ),
        ];
        for (name, change, expected) in cases {
            let mut source = Source::plain();
            let mut changed = post(8);
            change(&mut changed);
            source.posts.push(changed);
            let mut expected = expected.to_vec();
            expected.push((ShapeClass::PlainPage, 1, 1));
            assert_eq!(counted(&source), expected, "{name}");
        }
    }

    /// The order is that of the ids and not that of the rows, two posts of one
    /// day are in order, and a draft is in no order.
    #[test]
    fn a_backdated_post_is_one_after_a_later_date() {
        let mut source = Source::plain();
        let dated = |number, date: &str| LegacyPost {
            date: Some(day(date)),
            ..post(number)
        };
        source.posts = vec![
            dated(9, "2022-01-01"),
            dated(2, "2022-05-01"),
            dated(1, "2022-04-01"),
            dated(3, "2022-05-01"),
            dated(4, "2022-04-30"),
            LegacyPost {
                published: false,
                ..dated(5, "2021-01-01")
            },
        ];
        assert_eq!(
            source.shapes().count(ShapeClass::BackdatedPost),
            Some(ShapeCount::once(2)),
            "the posts 4 and 9"
        );
    }

    #[test]
    fn the_shapes_of_the_other_tables_are_counted() {
        let mut source = Source::plain();
        // Row 10, 11.
        source.menu = menu_of(&[
            LegacyMenuItem {
                lft: None,
                ..menu_item(4, None)
            },
            menu_item(5, Some(99)),
            menu_item(6, Some(13)),
        ]);
        // Row 12: two dates of five days; row 13: one day has one dish, four
        // have none.
        source.days = vec![
            canteen_day(1, "2019-09-02"),
            canteen_day(2, "2019-09-02"),
            canteen_day(3, "2019-09-03"),
            canteen_day(4, "2019-09-03"),
            canteen_day(5, "2019-09-03"),
            canteen_day(6, "2019-09-04"),
        ];
        source.day_dishes = vec![dish_of(1, 1), dish_of(6, 1), dish_of(6, 2)];
        // Row 14.
        source.label_groups = vec![grouped(1, 1), grouped(2, 1), grouped(3, 3), grouped(4, 1)];
        // Row 15, 16.
        source.pages.push(LegacyPage {
            template: "other".to_owned(),
            ..page(14)
        });
        source.pages.push(LegacyPage {
            extras: json!({ "meta_title": "Cím" }),
            ..page(15)
        });
        // Row 19.
        for (number, name) in [
            (10, Some("Dr. Próba Tanár")),
            (11, Some("dr. Próba Tanár")),
            (12, Some("Drágfi Próba")),
            (13, None),
        ] {
            source.colleagues.push(LegacyColleague {
                name: name.map(str::to_owned),
                ..colleague(number)
            });
        }
        // Row 20.
        source.post_labels = vec![link(3, 1), link(4, 1), link(3, 2), link(3, 3), link(5, 2)];
        assert_eq!(
            counted(&source),
            [
                (ShapeClass::UnpositionedMenuItem, 1, 1),
                (ShapeClass::MissingMenuPage, 1, 1),
                (ShapeClass::SharedCanteenDate, 5, 2),
                (ShapeClass::ShortCanteenDay, 5, 5),
                (ShapeClass::SharedLabelName, 3, 1),
                (ShapeClass::PlainPage, 1, 1),
                (ShapeClass::UnlinkedPage, 2, 2),
                (ShapeClass::DoctorName, 1, 1),
                (ShapeClass::SeveralLabels, 1, 1),
            ]
        );
    }

    #[test]
    fn the_odd_times_of_events_are_seconds_whole_days_and_clock_changes() {
        for (from, to, expected) in [
            ("2026-06-14T10:00:00", "2026-06-14T12:00:00", false),
            ("2026-06-14T10:00:07", "2026-06-14T12:00:00", true),
            ("2026-06-14T10:00:00", "2026-06-14T12:00:59", true),
            ("2026-06-14T00:00:00", "2026-06-15T23:59:00", true),
            ("2026-06-14T00:00:00", "2026-06-14T12:00:00", false),
            // The clock changes on 2026-03-29 and 2026-10-25.
            ("2026-03-28T10:00:00", "2026-03-29T10:00:00", true),
            ("2026-03-29T10:00:00", "2026-10-25T10:00:00", true),
            ("2026-03-29T10:00:00", "2026-03-30T10:00:00", false),
            // A time that the spring change skips, whose row is refused.
            ("2026-03-29T02:30:00", "2026-03-29T10:00:00", true),
        ] {
            assert_eq!(has_odd_time(&event(1, from, to)), expected, "{from} {to}");
        }
    }

    #[test]
    fn the_weeks_at_the_end_of_a_long_year_are_its_week_53_and_the_next() {
        for (date, expected) in [
            ("2026-12-27", false),
            ("2026-12-28", true),
            ("2027-01-03", true),
            ("2027-01-04", true),
            ("2027-01-10", true),
            ("2027-01-11", false),
            // 2025 has 52 weeks.
            ("2025-12-28", false),
            ("2026-01-01", false),
        ] {
            assert_eq!(is_at_long_year_end(day(date)), expected, "{date}");
        }
    }

    #[test]
    fn named_references_are_those_that_a_stored_body_never_holds() {
        for (source, expected) in [
            ("", 0),
            ("<p>K&ouml;nyv &eacute;s &ndash; toll</p>", 3),
            ("a &amp; b &lt; c &gt; d&nbsp;e &quot;f&quot;", 0),
            // Numeric references are not named, and these are none at all.
            ("&#337; &#x171; & &; &amp &ouml", 0),
            ("&frac12;", 1),
            ("&amp;eacute;", 0),
            ("&a b;", 0),
        ] {
            assert_eq!(named_references(source), expected, "{source}");
        }
    }

    /// In a plain text every reference counts, also one that a body keeps.
    #[test]
    fn a_plain_text_has_a_reference_of_any_name_or_number() {
        for text in [
            "R&eacute;gi c&iacute;m",
            "Kés &amp; villa",
            "a & b&nbsp;c",
            "&#337;",
            "&#039;",
            "&#x151;",
            "&#X151;",
        ] {
            assert!(has_reference([None, Some("Szöveg"), Some(text)]), "{text}");
        }
        for text in [
            "",
            "Kés & villa; tál",
            "a && b;",
            "&;",
            "&#;",
            "&#x;",
            "&#12a;",
            "&#xg;",
            "&#+1;",
            "&amp",
            "&9a;",
        ] {
            assert!(!has_reference([Some(text), Some("Szöveg")]), "{text}");
        }
    }

    /// The part of `bodies`, each as the body of post 91.
    fn part_of(bodies: &[&str]) -> ShapesPart {
        let mut part = ShapesPart::default();
        for body in bodies {
            let folder = InlineImageFolder::new(ContentEntity::Posts, 91);
            let normalised =
                normalise_with_images(body, &SANITIZER, InlineImages::PlannedIn(folder))
                    .expect("a body that settles");
            part.count_body(
                body,
                Some(NormalisedBody {
                    report: &normalised.report,
                    html: &normalised.html,
                }),
            );
        }
        part.end_bodies(ContentEntity::Posts);
        part.end_bodies(ContentEntity::Pages);
        part
    }

    /// One body per shape, or per rule of the normaliser that a shape counts,
    /// with the classes that it counts for.
    #[test]
    fn the_shapes_of_the_bodies_are_counted() {
        let wrapper = r#"<div data-oembed-url="https://youtu.be/AbCdEfGhIjK"><iframe src="https://www.youtube.com/embed/AbCdEfGhIjK"></iframe></div>"#;
        let cases: [(&str, &[(ShapeClass, usize)]); 14] = [
            ("<p>Szöveg &amp; kép</p>", &[]),
            (
                "<p>K&ouml;nyv &ndash;</p>",
                &[(ShapeClass::NamedReferences, 2)],
            ),
            (
                concat!(
                    r#"<p><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"></p>"#,
                    "<p>Szöveg</p>"
                ),
                &[(ShapeClass::InlineImage, 1)],
            ),
            (
                // One that becomes a file, a GIF header of 2×1 px, which is
                // all that N4 reads, beside one of 1×1 px, which is removed.
                concat!(
                    r#"<p><img src="data:image/gif;base64,R0lGODlhAgABAAAAAA==" alt="a">"#,
                    r#"<img src="data:image/gif;base64,R0lGODlhAQABAAAAAA=="></p>"#,
                ),
                &[(ShapeClass::InlineImage, 2)],
            ),
            (
                r#"<p><a href="https://backend.verseghy-gimnazium.net/storage/uploads/a.pdf">a</a> <a href="https://backend.verseghy-gimnazium.net/admin">b</a></p>"#,
                &[(ShapeClass::DeadHost, 2)],
            ),
            (
                wrapper,
                &[(ShapeClass::LegacyEmbed, 1), (ShapeClass::YoutubeIframe, 1)],
            ),
            (
                r#"<iframe src="https://padlet.com/embed/abc123def456" height="500"></iframe>"#,
                &[(ShapeClass::LegacyEmbed, 1)],
            ),
            (
                r#"<div data-oembed-url="https://padlet.com/proba/abc"><iframe src="https://padlet.com/embed/abc123def456" style="height: 700px"></iframe></div>"#,
                &[(ShapeClass::LegacyEmbed, 1)],
            ),
            (
                r#"<div data-oembed-url="https://video.example.org/v/1"><blockquote>Videó</blockquote></div>"#,
                &[(ShapeClass::LegacyEmbed, 1)],
            ),
            (
                r#"<iframe src="https://video.example.org/player/1"></iframe>"#,
                &[(ShapeClass::LegacyEmbed, 1)],
            ),
            (
                r#"<table style="width: 1000px"><tbody><tr><td>a</td></tr></tbody></table>"#,
                &[(ShapeClass::StretchedTable, 1)],
            ),
            (
                r#"<p><img src="/storage/uploads/a.jpg" alt="a" style="float: left; width: 300px">Szöveg</p>"#,
                &[(ShapeClass::FloatedImage, 1)],
            ),
            (
                r#"<p><img src="/storage/uploads/a.jpg" alt="a" width="701" height="10"></p><p><img src="/storage/uploads/b.jpg" alt="b" style="width: 700px"></p>"#,
                &[(ShapeClass::WideImage, 1)],
            ),
            (
                // Over content-v1's bound, where N7 takes the width away.
                r#"<p><img src="/storage/uploads/a.jpg" alt="a" style="width: 2400px"></p>"#,
                &[(ShapeClass::WideImage, 1)],
            ),
        ];
        for (body, expected) in cases {
            // A plain body beside it, which no count includes.
            let part = part_of(&[body, "<p>Szöveg</p>"]);
            let found: Vec<(ShapeClass, usize)> = ShapeClass::ALL
                .into_iter()
                .filter(|class| class.is_of_bodies())
                .map(|class| (class, part.count(class).expect("every body is counted")))
                .filter(|(_, count)| count.occurrences > 0)
                .map(|(class, count)| {
                    assert_eq!(count.rows, 1, "{class:?} in {body}");
                    (class, count.occurrences)
                })
                .collect();
            assert_eq!(found, expected, "{body}");
        }
    }

    /// The normaliser reports nothing of a body that it refuses, so only the
    /// source text of one counts.
    #[test]
    fn a_refused_body_counts_its_source_alone() {
        let mut part = ShapesPart::default();
        part.count_body(r#"<p>K&ouml;nyv <img src="data:x"></p>"#, None);
        part.end_bodies(ContentEntity::Posts);
        part.end_bodies(ContentEntity::Pages);
        assert_eq!(
            part.count(ShapeClass::NamedReferences),
            Some(ShapeCount::once(1))
        );
        assert_eq!(
            part.count(ShapeClass::InlineImage),
            Some(ShapeCount::default())
        );
    }

    /// Half a count never looks like a whole one: the classes of the bodies
    /// have none until the posts' and the pages' bodies are all counted.
    #[test]
    fn a_run_that_stopped_before_the_last_body_has_no_counts_of_bodies() {
        let mut part = Source::plain().shapes();
        for table in ContentEntity::ALL {
            for class in ShapeClass::ALL {
                assert_eq!(
                    part.count(class).is_none(),
                    class.is_of_bodies(),
                    "{class:?}"
                );
            }
            part.count_body("<p>K&ouml;nyv</p>", None);
            part.end_bodies(table);
        }
        for class in ShapeClass::ALL {
            assert!(part.count(class).is_some(), "{class:?}");
        }
    }

    /// `row` after `change`.
    fn with<T>(mut row: T, change: impl FnOnce(&mut T)) -> T {
        change(&mut row);
        row
    }

    #[test]
    fn the_rows_with_a_blank_text_or_no_token_are_listed() {
        let blank = || Some(" \u{a0}\n\t".to_owned());
        let mut source = Source::plain();
        source.posts.extend([
            with(post(20), |post| post.description = blank()),
            with(post(21), |post| {
                post.description = None;
                post.preview_token = None;
            }),
        ]);
        source.authors.extend([
            with(author(22), |author| author.description = blank()),
            with(author(23), |author| {
                author.description = Some(String::new());
            }),
        ]);
        source.colleagues.extend([
            with(colleague(24), |colleague| colleague.jobs = blank()),
            with(colleague(25), |colleague| colleague.subjects = blank()),
            with(colleague(26), |colleague| colleague.roles = blank()),
            with(colleague(27), |colleague| colleague.awards = blank()),
        ]);
        let time = "2026-06-14T10:00:00";
        source.events.push(with(event(28, time, time), |event| {
            event.description = blank();
        }));
        source
            .pages
            .push(with(page(29), |page| page.name = " ".to_owned()));
        assert_eq!(
            taken(&source),
            [
                (Fallback::PostDescription, 1, Some(vec![20])),
                (Fallback::PostPreviewToken, 1, Some(vec![21])),
                (Fallback::AuthorDescription, 2, Some(vec![22, 23])),
                (Fallback::ColleagueText, 4, Some(vec![24, 25, 26, 27])),
                (Fallback::EventDescription, 1, Some(vec![28])),
                (Fallback::PageName, 1, Some(vec![29])),
            ]
        );
    }

    /// One of a row's two times is enough, whichever it is.
    #[test]
    fn the_rows_with_an_odd_day_or_time_are_listed_and_the_accounts_counted() {
        let mut source = Source::plain();
        source.days.extend([
            // A Saturday, a Sunday, the last weekday before the first day, and
            // the first day itself.
            canteen_day(20, "2019-09-07"),
            canteen_day(21, "2019-09-08"),
            canteen_day(22, "2019-03-29"),
            canteen_day(23, "2019-04-01"),
            // In the hour that 2019-10-27 repeats.
            with(canteen_day(24, "2019-10-28"), |day| {
                day.updated_at = wall("2019-10-27T02:30:00");
            }),
            with(canteen_day(25, "2019-10-29"), |day| {
                day.created_at = wall("2019-10-27T02:30:00");
            }),
            // After the cut-off the values are UTC, which repeats no hour.
            with(canteen_day(26, "2022-11-02"), |day| {
                day.updated_at = wall("2022-10-30T02:30:00");
            }),
        ]);
        source.events.extend([
            event(27, "2026-10-25T02:30:00", "2026-10-25T12:00:00"),
            event(28, "2026-10-24T12:00:00", "2026-10-25T02:30:00"),
        ]);
        source.menu = menu_of(&[
            with(menu_item(29, None), |item| item.created_at = None),
            with(menu_item(30, None), |item| item.updated_at = None),
        ]);
        // The accounts of `user` have neither time.
        let at = Some(instant("2021-07-01T10:00:00Z"));
        source.users.extend([
            user(31, "eva@example.test"),
            with(user(32, "ivan@example.test"), |user| user.created_at = at),
            with(user(33, "pal@example.test"), |user| user.updated_at = at),
        ]);
        assert_eq!(
            taken(&source),
            [
                (Fallback::CanteenDay, 3, Some(vec![20, 21, 22])),
                (Fallback::CanteenRepeatedHour, 2, Some(vec![24, 25])),
                (Fallback::EventRepeatedHour, 2, Some(vec![27, 28])),
                (Fallback::MenuTimes, 2, Some(vec![29, 30])),
                (Fallback::UserTimes, 3, None),
            ]
        );
    }

    /// Every plain text of every table is looked at, one row for each, and the
    /// ids of the accounts stay out.
    #[test]
    fn a_character_reference_in_a_plain_text_is_listed() {
        let name = || "R&eacute;gi".to_owned();
        let text = || Some(name());
        let mut source = Source::plain();
        source.posts.extend([
            with(post(20), |post| post.title = name()),
            with(post(21), |post| post.description = text()),
            // A body is no plain text: it is row 1 of the table.
            with(post(22), |post| post.content = text()),
        ]);
        source.labels.push(label(23, &name()));
        source.authors.extend([
            with(author(24), |author| author.name = name()),
            with(author(25), |author| author.description = text()),
        ]);
        source.colleagues.extend([
            with(colleague(26), |colleague| colleague.name = text()),
            with(colleague(27), |colleague| colleague.jobs = text()),
            with(colleague(28), |colleague| colleague.subjects = text()),
            with(colleague(29), |colleague| colleague.roles = text()),
            with(colleague(30), |colleague| colleague.awards = text()),
        ]);
        source.dishes.push(dish(31, &name()));
        let time = "2026-06-14T10:00:00";
        source.events.extend([
            with(event(32, time, time), |event| event.title = name()),
            with(event(33, time, time), |event| event.description = text()),
        ]);
        source.pages.extend([
            with(page(34), |page| page.title = name()),
            with(page(35), |page| page.name = name()),
        ]);
        source.menu = menu_of(&[with(menu_item(36, None), |item| item.name = name())]);
        source.users[0].name = name();
        let listed: Vec<(PlainTexts, Option<Vec<u32>>)> = taken(&source)
            .into_iter()
            .map(|(fallback, _, ids)| match fallback {
                Fallback::Reference(texts) => (texts, ids),
                other => panic!("{other:?} is no reference"),
            })
            .collect();
        assert_eq!(
            listed,
            [
                (PlainTexts::Posts, Some(vec![20, 21])),
                (PlainTexts::Labels, Some(vec![23])),
                (PlainTexts::Authors, Some(vec![24, 25])),
                (PlainTexts::Colleagues, Some(vec![26, 27, 28, 29, 30])),
                (PlainTexts::Dishes, Some(vec![31])),
                (PlainTexts::Events, Some(vec![32, 33])),
                (PlainTexts::Pages, Some(vec![34, 35])),
                (PlainTexts::Menu, Some(vec![36])),
                (PlainTexts::Users, None),
            ]
        );
    }

    #[test]
    fn the_fallbacks_are_in_their_order_and_only_the_accounts_are_sealed() {
        let sorted: BTreeSet<Fallback> = Fallback::ALL.into_iter().collect();
        assert!(sorted.into_iter().eq(Fallback::ALL));
        let words: BTreeSet<(&str, &str)> = Fallback::ALL
            .into_iter()
            .map(|branch| (branch.table(), branch.rule()))
            .collect();
        assert_eq!(words.len(), Fallback::ALL.len(), "each has its own line");
        for branch in Fallback::ALL {
            assert_eq!(branch.is_sealed(), branch.table() == "users", "{branch:?}");
        }
    }

    #[test]
    fn an_index_image_of_another_form_is_an_unknown_shape() {
        let mut source = Source::plain();
        let named = |number, path: &str| LegacyPost {
            index_image: Some(path.to_owned()),
            ..post(number)
        };
        source.posts.extend([
            named(20, "index/kep.jpg"),
            named(21, &format!("{}.jpg", "0a".repeat(16))),
            named(22, &format!("index/{}.jpg", "0A".repeat(16))),
            named(23, ""),
            named(24, &format!("index/{}.png", "1b".repeat(16))),
            LegacyPost {
                index_image: None,
                ..post(25)
            },
            // `apply` would import a draft as it does a published post.
            LegacyPost {
                published: false,
                ..named(26, "index/vazlat.jpg")
            },
        ]);
        let shapes = source.shapes();
        let found: Vec<u32> = shapes.unknown().iter().map(|row| row.id.get()).collect();
        assert_eq!(found, [20, 21, 22, 23, 26]);
        let line = shapes.unknown()[0].to_string();
        assert_eq!(
            line,
            "posts_data id 20: index_image is not a path index/<32 lower-case hexadecimal \
             digits>.<extension>"
        );
        assert!(!line.contains("kep"), "never the value");
    }

    proptest! {
        /// Whatever ids and dates the posts have, the counts say no more than
        /// there are rows, and the ids that the part names are the source's.
        #[test]
        fn the_counts_and_ids_are_of_the_source(
            posts in proptest::collection::btree_map(
                1_u32..500,
                (
                    proptest::option::of(0_i64..20_000),
                    any::<bool>(),
                    proptest::option::of("[a-z/0-9.]{0,45}"),
                    proptest::option::of("[ \t\u{a0}a]{0,3}"),
                ),
                0..20,
            ),
        ) {
            let mut source = Source::plain();
            let first = day("1970-01-01");
            source.posts = posts
                .iter()
                .map(|(&number, (date, published, image, description))| LegacyPost {
                    date: date.map(|days| first + TimeDelta::days(days)),
                    published: *published,
                    index_image: image.clone(),
                    description: description.clone(),
                    ..post(number)
                })
                .collect();
            let shapes = source.shapes();
            for class in ShapeClass::ALL.into_iter().filter(|class| !class.is_of_bodies()) {
                let count = shapes.count(class).expect("counted");
                prop_assert!(count.rows <= posts.len().max(1), "{class:?}");
            }
            prop_assert!(
                shapes.unknown().iter().all(|row| posts.contains_key(&row.id.get()))
            );
            let blank = posts
                .values()
                .filter(|(_, _, _, text)| text.as_ref().is_some_and(|text| !text.contains('a')))
                .count();
            prop_assert_eq!(shapes.fallbacks()[0].rows, blank);
            // Equal rows give an equal part (V12).
            prop_assert_eq!(shapes, source.shapes());
        }

        /// The references of a text are counted one by one, wherever they are.
        #[test]
        fn every_named_reference_counts(
            parts in proptest::collection::vec("(&[a-z]{6,8};|[a-z ]{0,5}|&#[0-9]{1,3};)", 0..20),
        ) {
            let named = parts
                .iter()
                .filter(|part| part.starts_with('&') && !part.starts_with("&#"))
                .count();
            prop_assert_eq!(named_references(&parts.concat()), named);
        }

        /// A shared key counts every row that has it.
        #[test]
        fn the_shared_keys_are_those_of_two_rows_or_more(
            keys in proptest::collection::vec(0_u32..6, 0..30),
        ) {
            let count = ShapeCount::shared(keys.iter());
            let rows_with = |key: &u32| keys.iter().filter(|&other| other == key).count();
            prop_assert_eq!(count.rows, keys.iter().filter(|key| rows_with(key) > 1).count());
            let shared: BTreeSet<&u32> = keys.iter().filter(|key| rows_with(key) > 1).collect();
            prop_assert_eq!(count.occurrences, shared.len());
        }
    }
}
