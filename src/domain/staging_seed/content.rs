//! The invented content that the `staging_seed` task writes (ADR 0113 §5).
//!
//! It is what a visitor and an editor need to click through staging: posts
//! (published, featured, drafts), information pages, authors, labels,
//! colleagues under every heading of their page, a menu with a submenu,
//! notices of every priority, and the canteen's week that holds the day of
//! the run. What the admin can do with it is the point, so the bodies hold
//! one of each thing that an editor writes: headings, lists, a table, a
//! quotation, a link, a line.
//!
//! **Everything here is invented, and says so.** No name is a person's: each
//! is a word such as „Próba” or „Minta” with a first name that starts with
//! the same letter. No text comes from the live website or from the legacy
//! database, and whoever adds one writes it new. Two notices and the first
//! page say that the site is a trial, for a visitor who finds it by chance.
//!
//! The lists are plain constants. They become records only through the same
//! checks as an editor's save (`PostInput::check` and its siblings) and the
//! content write service, which the unit tests below run over every one of
//! them, so a text that breaks a rule fails here and not in the operator's
//! terminal. The bodies are written in the canonical form of editor.md §3, so
//! the sanitiser changes nothing in them.
//!
//! Dates are not constants: a post is a number of days old and the canteen's
//! week is the week of the run, so staging looks alive whenever it is filled.
//! A post cannot be scheduled: `posts.publish_at` is reserved and nothing may
//! write it (ADR 0018 §1.6), so there is no scheduled one here either.

use core::fmt;

use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime};

use super::super::{
    canteen::week::{CanteenWeek, WeekError},
    colleagues::ColleagueCategory,
    dishes::DishCourse,
    notices::NoticePriority,
};

/// An author of the invented posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleAuthor {
    /// The name, by which [`SamplePost::author`] names it.
    pub name: &'static str,
    /// The description, if any.
    pub description: Option<&'static str>,
}

/// A label of the invented posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleLabel {
    /// The name, by which [`SamplePost::labels`] names it.
    pub name: &'static str,
    /// The colour, `#RRGGBB`.
    pub color: &'static str,
}

/// An invented post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SamplePost {
    /// The title.
    pub title: &'static str,
    /// The short description, if any.
    pub description: Option<&'static str>,
    /// The name of its author ([`AUTHORS`]); `None` only for a draft.
    pub author: Option<&'static str>,
    /// The names of its labels ([`LABELS`]).
    pub labels: &'static [&'static str],
    /// The colour, `#RRGGBB`, in which its picture is drawn too
    /// ([`super::placeholder::picture`]).
    pub color: &'static str,
    /// How many days before the day of the run it is dated.
    pub days_ago: u64,
    /// Whether it is featured.
    pub featured: bool,
    /// Whether it is published; a post that is not is a draft.
    pub published: bool,
    /// The body, in the canonical form of editor.md §3.
    pub body: &'static str,
}

/// An invented information page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SamplePage {
    /// The title.
    pub title: &'static str,
    /// The slug, by which [`SampleTarget::Page`] names it.
    pub slug: &'static str,
    /// The internal note, if any.
    pub internal_note: Option<&'static str>,
    /// The SEO description, if any.
    pub seo_description: Option<&'static str>,
    /// Whether it is published; a page that is not is hidden.
    pub published: bool,
    /// The body, in the canonical form of editor.md §3.
    pub body: &'static str,
}

/// What an invented menu item links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleTarget {
    /// The page of [`PAGES`] with this slug.
    Page(&'static str),
    /// A path of the public site.
    Internal(&'static str),
    /// An address elsewhere, only ever of an example domain (RFC 2606).
    External(&'static str),
}

/// An invented menu item. The menu has two levels (ADR 0018 §3.2), so the
/// items of [`MENU`] have children and those have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleMenuItem {
    /// The name.
    pub name: &'static str,
    /// What it links.
    pub target: SampleTarget,
    /// The items below it, in order.
    pub children: &'static [SampleMenuItem],
}

/// An invented colleague.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleColleague {
    /// The name.
    pub name: &'static str,
    /// The jobs, if any.
    pub jobs: Option<&'static str>,
    /// The subjects, if any.
    pub subjects: Option<&'static str>,
    /// The roles, if any.
    pub roles: Option<&'static str>,
    /// The heading of the public page.
    pub category: ColleagueCategory,
    /// The awards, one per line, if any.
    pub awards: Option<&'static str>,
}

/// An invented notice of the home page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleNotice {
    /// The message.
    pub message: &'static str,
    /// The link, if any.
    pub link: Option<&'static str>,
    /// The priority.
    pub priority: NoticePriority,
    /// For how many days after the day of the run it is shown; `None` for no
    /// end.
    pub visible_for_days: Option<u64>,
}

/// An invented dish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleDish {
    /// The name, by which [`WEEK`] names it.
    pub name: &'static str,
    /// The course.
    pub course: DishCourse,
}

/// The invented authors.
pub const AUTHORS: &[SampleAuthor] = &[
    SampleAuthor {
        name: "Próba szerkesztőség",
        description: Some("A kitalált iskolai hírek kitalált szerkesztői."),
    },
    SampleAuthor {
        name: "Minta diáktanács",
        description: Some("Egy nem létező diáktanács, amely a próbaoldalon ír."),
    },
    SampleAuthor {
        name: "Teszt könyvtár",
        description: None,
    },
];

/// The invented labels.
pub const LABELS: &[SampleLabel] = &[
    SampleLabel {
        name: "Próbahír",
        color: "#1E88E5",
    },
    SampleLabel {
        name: "Mintaverseny",
        color: "#E53935",
    },
    SampleLabel {
        name: "Tesztprogram",
        color: "#43A047",
    },
    SampleLabel {
        name: "Kitalált közélet",
        color: "#8E24AA",
    },
];

/// The invented posts, in the order in which the task writes them.
pub const POSTS: &[SamplePost] = &[
    SamplePost {
        title: "Papírsárkányok a próbaudvaron",
        description: Some("Kitalált beszámoló egy délutánról, amelyen semmi sem történt meg."),
        author: Some("Minta diáktanács"),
        labels: &["Próbahír", "Tesztprogram"],
        color: "#1E88E5",
        days_ago: 1,
        featured: true,
        published: true,
        body: "<p>Ez egy <strong>kitalált hír</strong>: a szöveg csak azért van itt, hogy a \
               próbaoldalon legyen mit megnyitni.</p>\
               <h2>Mi történt volna?</h2>\
               <p>A képzeletbeli sárkányépítők három csapatban indultak volna, és a szél is \
               megérkezett volna időben.</p>\
               <ul><li>piros csapat: hat papírsárkány</li><li>kék csapat: négy papírsárkány</li>\
               <li>zöld csapat: egy nagyon hosszú zsinór</li></ul>\
               <blockquote>Ha nem lenne kitalálva, igaz is lehetne.</blockquote>",
    },
    SamplePost {
        title: "Mintaverseny kitalált eredményekkel",
        description: Some("Táblázat a próbaoldal táblázatainak kipróbálásához."),
        author: Some("Próba szerkesztőség"),
        labels: &["Mintaverseny"],
        color: "#E53935",
        days_ago: 3,
        featured: true,
        published: true,
        body: "<p>A verseny nem létezik, a pontszámok sem.</p>\
               <table style=\"border-collapse: collapse; max-width: fit-content\">\
               <tbody style=\"display: table-row-group\">\
               <tr><th>Csapat</th><th>Pont</th></tr>\
               <tr><td>Képzelt kockák</td><td>42</td></tr>\
               <tr><td>Próba prímek</td><td>37</td></tr>\
               <tr><td>Minta mértanosok</td><td>31</td></tr></tbody></table>\
               <p>A <em>különdíjat</em> a legszebb kitalált magyarázat kapta volna.</p>",
    },
    SamplePost {
        title: "Új polc a tesztkönyvtárban",
        description: Some("Egy polc, amelyen minden könyv címe kitalált."),
        author: Some("Teszt könyvtár"),
        labels: &["Próbahír"],
        color: "#00897B",
        days_ago: 6,
        featured: false,
        published: true,
        body: "<h2>A polc tartalma</h2>\
               <ol><li>A gomb, amelyet senki sem nyomott meg</li>\
               <li>Bevezetés a helykitöltésbe</li>\
               <li>Száz oldal próbaszöveg</li></ol>\
               <p>A kölcsönzés szabályait a <a href=\"https://example.org/\" target=\"_blank\" \
               rel=\"noopener noreferrer\">példaoldal</a> sem ismerteti.</p>",
    },
    SamplePost {
        title: "Képzelt kirándulás a Mintahegyre",
        description: Some("Útvonal egy hegyre, amely egyetlen térképen sincs rajta."),
        author: Some("Minta diáktanács"),
        labels: &["Tesztprogram", "Kitalált közélet"],
        color: "#43A047",
        days_ago: 10,
        featured: false,
        published: true,
        body: "<p>A gyülekező helye a Próba tér, az indulás ideje a kitalált reggel.</p>\
               <h3>Mit hozz magaddal?</h3>\
               <ul><li>képzelőerőt</li><li>egy nem létező térképet</li>\
               <li>esőkabátot, mert a próbaoldalon is eshet</li></ul>\
               <hr>\
               <p>A túra hossza: <strong>0 km</strong>.</p>",
    },
    SamplePost {
        title: "Próbakoncert láthatatlan zenekarral",
        description: None,
        author: Some("Próba szerkesztőség"),
        labels: &["Kitalált közélet"],
        color: "#8E24AA",
        days_ago: 16,
        featured: false,
        published: true,
        body: "<p>A műsoron három rövid darab szerepelt volna:</p>\
               <ol><li>Nyitány helykitöltőre</li><li>Keringő próbahangra</li>\
               <li>Csend, ráadásként</li></ol>\
               <p>Ennek a hírnek szándékosan nincs rövid leírása.</p>",
    },
    SamplePost {
        title: "Hosszú című kitalált hír, amellyel az látszik, hogyan törik több sorba egy cím a \
                próbaoldal kártyáin",
        description: Some("A leírása viszont rövid."),
        author: Some("Teszt könyvtár"),
        labels: &[
            "Próbahír",
            "Mintaverseny",
            "Tesztprogram",
            "Kitalált közélet",
        ],
        color: "#FB8C00",
        days_ago: 24,
        featured: false,
        published: true,
        body: "<p>Ennek a hírnek minden kitalált címkéje megvan, hogy a kártyán egymás mellett is \
               látszódjanak.</p>",
    },
    SamplePost {
        title: "Félkész próbahír",
        description: Some("Piszkozat, amelyet a szerkesztő még nem tett közzé."),
        author: Some("Próba szerkesztőség"),
        labels: &["Próbahír"],
        color: "#546E7A",
        days_ago: 0,
        featured: false,
        published: false,
        body: "<p>Ez a piszkozat csak az adminisztrációs felületen és az előnézetben látszik.</p>\
               <p>A második bekezdése még hiányzik.</p>",
    },
    SamplePost {
        title: "Szerző nélküli próbapiszkozat",
        description: None,
        author: None,
        labels: &[],
        color: "#6D4C41",
        days_ago: 2,
        featured: false,
        published: false,
        body: "<p>Szerző nélkül ez a piszkozat nem tehető közzé: ezen kipróbálható az \
               admin hibaüzenete.</p>",
    },
];

/// The invented information pages.
pub const PAGES: &[SamplePage] = &[
    SamplePage {
        title: "Erről a próbaoldalról",
        slug: "errol-a-probaoldalrol",
        internal_note: Some("A próbaoldal magyarázata; az Információk menüben is szerepel."),
        seo_description: Some("Próbaoldal kitalált tartalommal."),
        published: true,
        body: "<p>Ez az iskola honlapjának <strong>próbaváltozata</strong>. Itt minden név, hír, \
               étlap és kép kitalált.</p>\
               <h2>Mire való?</h2>\
               <p>Az új adminisztrációs felület kipróbálására. Ami itt történik, az a valódi \
               honlapon nem látszik.</p>",
    },
    SamplePage {
        title: "Mintaszakkörök",
        slug: "mintaszakkorok",
        internal_note: None,
        seo_description: Some("Kitalált szakkörök kitalált időpontokkal."),
        published: true,
        body: "<table style=\"border-collapse: collapse; max-width: fit-content\">\
               <tbody style=\"display: table-row-group\">\
               <tr><th>Szakkör</th><th>Nap</th><th>Terem</th></tr>\
               <tr><td>Képzelt kémia</td><td>hétfő</td><td>P1</td></tr>\
               <tr><td>Próbarajz</td><td>szerda</td><td>P2</td></tr>\
               <tr><td>Tesztsakk</td><td>péntek</td><td>P3</td></tr></tbody></table>\
               <p>Egyik szakkör sem létezik.</p>",
    },
    SamplePage {
        title: "Kitalált házirend",
        slug: "kitalalt-hazirend",
        internal_note: None,
        seo_description: None,
        published: true,
        body: "<h2>Három próbaszabály</h2>\
               <ol><li>A próbaoldalon mindent szabad kipróbálni.</li>\
               <li>Valódi adatot ide senki sem ír.</li>\
               <li>Ami elromlik, azt újra lehet tölteni.</li></ol>",
    },
    SamplePage {
        title: "Rejtett próbaoldal",
        slug: "rejtett-probaoldal",
        internal_note: Some("Szándékosan rejtett: így néz ki a listában egy rejtett oldal."),
        seo_description: None,
        published: false,
        body: "<p>Ezt az oldalt a látogatók nem érik el.</p>",
    },
];

/// The invented menu: a link to a page, a page with a submenu, a path of the
/// public site and an address elsewhere.
pub const MENU: &[SampleMenuItem] = &[
    SampleMenuItem {
        name: "A próbaoldalról",
        target: SampleTarget::Page("errol-a-probaoldalrol"),
        children: &[],
    },
    SampleMenuItem {
        name: "Mintadiákoknak",
        target: SampleTarget::Page("mintaszakkorok"),
        children: &[
            SampleMenuItem {
                name: "Mintaszakkörök",
                target: SampleTarget::Page("mintaszakkorok"),
                children: &[],
            },
            SampleMenuItem {
                name: "Kitalált házirend",
                target: SampleTarget::Page("kitalalt-hazirend"),
                children: &[],
            },
        ],
    },
    SampleMenuItem {
        name: "Kezdőlap",
        target: SampleTarget::Internal("/"),
        children: &[],
    },
    SampleMenuItem {
        name: "Példa külső oldal",
        target: SampleTarget::External("https://example.org/"),
        children: &[],
    },
];

/// The invented colleagues, at least one under every heading.
pub const COLLEAGUES: &[SampleColleague] = &[
    SampleColleague {
        name: "Próba Piroska",
        jobs: Some("Képzelt igazgató"),
        subjects: None,
        roles: Some("A próbaoldal vezetője"),
        category: ColleagueCategory::Management,
        awards: Some("Kitalált érdemérem\nMintaoklevél"),
    },
    SampleColleague {
        name: "Minta Mihály",
        jobs: Some("Képzelt igazgatóhelyettes"),
        subjects: Some("próbamatematika"),
        roles: None,
        category: ColleagueCategory::Management,
        awards: None,
    },
    SampleColleague {
        name: "Teszt Tivadar",
        jobs: Some("Mintatanár"),
        subjects: Some("képzelt kémia, tesztfizika"),
        roles: Some("A próbalabor felelőse"),
        category: ColleagueCategory::Teachers,
        awards: Some("Az év kitalált kísérlete"),
    },
    SampleColleague {
        name: "Kitalált Katalin",
        jobs: Some("Mintatanár"),
        subjects: Some("próbairodalom"),
        roles: None,
        category: ColleagueCategory::Teachers,
        awards: None,
    },
    SampleColleague {
        name: "Fiktív Fruzsina",
        jobs: None,
        subjects: Some("mintarajz"),
        roles: None,
        category: ColleagueCategory::Lecturers,
        awards: None,
    },
    SampleColleague {
        name: "Helykitöltő Hedvig",
        jobs: Some("Próbatitkár"),
        subjects: None,
        roles: None,
        category: ColleagueCategory::Administration,
        awards: None,
    },
    SampleColleague {
        name: "Képzelt Kázmér",
        jobs: Some("Mintagondnok"),
        subjects: None,
        roles: None,
        category: ColleagueCategory::Maintenance,
        awards: None,
    },
];

/// The invented notices, one of every priority.
pub const NOTICES: &[SampleNotice] = &[
    SampleNotice {
        message: "Ez az iskola honlapjának próbaváltozata: minden itt látható tartalom kitalált.",
        link: Some("https://example.org/"),
        priority: NoticePriority::High,
        visible_for_days: None,
    },
    SampleNotice {
        message: "Mintaszünet: a próbaoldal képzelt büféje ma zárva tart.",
        link: None,
        priority: NoticePriority::Medium,
        visible_for_days: Some(14),
    },
    SampleNotice {
        message: "Kitalált emlékeztető: a próbaoldalra ne írjon senki valódi adatot.",
        link: None,
        priority: NoticePriority::Low,
        visible_for_days: Some(60),
    },
];

/// A dish of [`DISHES`].
///
/// - `name`: its name.
/// - `course`: its course.
const fn dish(name: &'static str, course: DishCourse) -> SampleDish {
    SampleDish { name, course }
}

/// The invented canteen's dishes.
pub const DISHES: &[SampleDish] = &[
    dish("Próbaleves betűtésztával", DishCourse::Soup),
    dish("Mintaleves három zöldségből", DishCourse::Soup),
    dish("Képzelt krémleves", DishCourse::Soup),
    dish("Tesztfasírt burgonyával", DishCourse::MainDish),
    dish("Kitalált tészta sajttal", DishCourse::MainDish),
    dish("Mintafőzelék feltéttel", DishCourse::MainDish),
    dish("Próbapalacsinta", DishCourse::Dessert),
    dish("Képzelt gyümölcs", DishCourse::Dessert),
];

/// The canteen's week, Monday to Friday: the names of each day's dishes
/// ([`DISHES`]), in slot order. A day has two or three (ADR 0018 §4.1), and
/// a dish may come back on another day.
pub const WEEK: [&[&str]; 5] = [
    &[
        "Próbaleves betűtésztával",
        "Tesztfasírt burgonyával",
        "Képzelt gyümölcs",
    ],
    &["Mintaleves három zöldségből", "Kitalált tészta sajttal"],
    &[
        "Képzelt krémleves",
        "Mintafőzelék feltéttel",
        "Próbapalacsinta",
    ],
    &["Próbaleves betűtésztával", "Kitalált tészta sajttal"],
    &[
        "Mintaleves három zöldségből",
        "Tesztfasírt burgonyával",
        "Mintafőzelék feltéttel",
    ],
];

/// The last minute of a day, until which a notice with an end is shown. It
/// only ever runs while the compiler evaluates it, so a wrong literal would
/// fail the build.
const LAST_MINUTE: NaiveTime = match NaiveTime::from_hms_opt(23, 59, 0) {
    Some(time) => time,
    None => panic!("23:59 is not a time"),
};

/// Why the day of the run gives no dates for the content: a clock that is
/// far off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DateError {
    /// The day is in no week that the canteen stores.
    #[error("the canteen has no week for {today}: {source}; correct the clock of this machine")]
    Week {
        /// The day of the run.
        today: NaiveDate,
        /// Why not.
        source: WeekError,
    },
    /// A date before or after it is not in the calendar.
    #[error("no date lies {days} days from {today}; correct the clock of this machine")]
    OutOfRange {
        /// The day of the run.
        today: NaiveDate,
        /// The distance.
        days: u64,
    },
}

/// The day of `post`.
///
/// - `post`: the post.
/// - `today`: the Budapest day of the run.
///
/// # Errors
///
/// [`DateError::OutOfRange`] when the calendar ends before it.
pub fn post_day(post: &SamplePost, today: NaiveDate) -> Result<NaiveDate, DateError> {
    let days = post.days_ago;
    today
        .checked_sub_days(Days::new(days))
        .ok_or(DateError::OutOfRange { today, days })
}

/// Until when the home page shows `notice`, as a Budapest wall time: 23:59 of
/// its last day, a time that no clock change repeats or skips. `None` for a
/// notice without an end.
///
/// - `notice`: the notice.
/// - `today`: the Budapest day of the run.
///
/// # Errors
///
/// [`DateError::OutOfRange`] when the calendar ends before it.
pub fn notice_end(
    notice: &SampleNotice,
    today: NaiveDate,
) -> Result<Option<NaiveDateTime>, DateError> {
    let Some(days) = notice.visible_for_days else {
        return Ok(None);
    };
    today
        .checked_add_days(Days::new(days))
        .map(|day| Some(day.and_time(LAST_MINUTE)))
        .ok_or(DateError::OutOfRange { today, days })
}

/// Monday to Friday of the ISO week that holds the day of the run, the days
/// of [`WEEK`].
///
/// - `today`: the Budapest day of the run.
///
/// # Errors
///
/// [`DateError::Week`] for a day outside the weeks that the canteen stores.
pub fn canteen_days(today: NaiveDate) -> Result<[NaiveDate; 5], DateError> {
    CanteenWeek::containing(today)
        .map(CanteenWeek::weekdays)
        .map_err(|source| DateError::Week { today, source })
}

/// How many records of each kind a run writes. The `Display` text lists them
/// for the operator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// The authors.
    pub authors: usize,
    /// The labels.
    pub labels: usize,
    /// The published posts, the featured ones among them.
    pub published_posts: usize,
    /// The drafts.
    pub drafts: usize,
    /// The information pages, the hidden one among them.
    pub pages: usize,
    /// The menu items of both levels.
    pub menu_items: usize,
    /// The colleagues.
    pub colleagues: usize,
    /// The notices.
    pub notices: usize,
    /// The dishes.
    pub dishes: usize,
    /// The canteen days.
    pub canteen_days: usize,
}

impl Counts {
    /// What a run is going to write: the sizes of this module's lists.
    #[must_use]
    pub fn planned() -> Self {
        let published_posts = POSTS.iter().filter(|post| post.published).count();
        Self {
            authors: AUTHORS.len(),
            labels: LABELS.len(),
            published_posts,
            drafts: POSTS.len() - published_posts,
            pages: PAGES.len(),
            menu_items: MENU.iter().map(|item| 1 + item.children.len()).sum(),
            colleagues: COLLEAGUES.len(),
            notices: NOTICES.len(),
            dishes: DISHES.len(),
            canteen_days: WEEK.len(),
        }
    }
}

impl fmt::Display for Counts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} authors, {} labels, {} published posts and {} drafts with a generated picture \
             each, {} pages, {} menu items, {} colleagues, {} notices, {} dishes and {} canteen \
             days",
            self.authors,
            self.labels,
            self.published_posts,
            self.drafts,
            self.pages,
            self.menu_items,
            self.colleagues,
            self.notices,
            self.dishes,
            self.canteen_days
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use chrono::{Datelike, Weekday};
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        authors::AuthorInput,
        canteen::CanteenDayInput,
        colleagues::ColleagueInput,
        dishes::DishInput,
        labels::LabelInput,
        menu::{MenuItemInput, MenuItemKind},
        notices::NoticeInput,
        pages::{PageInput, PageSave},
        posts::{PostFlags, PostInput},
        rich_text::{AdminWrite, SanitizePolicy, Sanitizer, check_admin_write},
        slug,
    };

    /// A day of the run.
    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 23).expect("a day")
    }

    /// Every item of the menu, each parent before its children.
    fn menu_items() -> impl Iterator<Item = &'static SampleMenuItem> {
        MENU.iter()
            .flat_map(|item| std::iter::once(item).chain(item.children))
    }

    /// The names of `items`, each checked to be there once.
    fn once<'a>(items: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        let mut names = BTreeSet::new();
        for name in items {
            assert!(names.insert(name), "{name:?} is there twice");
        }
        names
    }

    #[test]
    fn every_record_passes_the_rules_of_an_editors_save() {
        for author in AUTHORS {
            AuthorInput::check(author.name, author.description).expect(author.name);
        }
        for label in LABELS {
            LabelInput::check(label.name, label.color).expect(label.name);
        }
        for post in POSTS {
            let day = post_day(post, today()).expect(post.title);
            let flags = PostFlags {
                featured: post.featured,
                published: post.published,
            };
            let input = PostInput::check(
                post.title,
                post.description,
                Some(day),
                [],
                None,
                post.color,
                flags,
            )
            .expect(post.title);
            assert_eq!(input.title(), post.title, "nothing to trim");
        }
        for page in PAGES {
            PageInput::check(
                PageSave::Edit,
                page.title,
                Some(page.slug),
                page.internal_note,
                page.seo_description,
                page.published,
            )
            .expect(page.title);
            // The slug is the one that the title gives, as an editor who
            // left the field empty would get.
            assert_eq!(slug::generate(page.title, &[].into()), page.slug);
        }
        for colleague in COLLEAGUES {
            ColleagueInput::check(
                colleague.name,
                colleague.jobs,
                colleague.subjects,
                colleague.roles,
                Some(colleague.category),
                colleague.awards,
            )
            .expect(colleague.name);
        }
        for notice in NOTICES {
            let end = notice_end(notice, today()).expect(notice.message);
            NoticeInput::check(notice.message, notice.link, Some(notice.priority), end)
                .expect(notice.message);
        }
        for dish in DISHES {
            DishInput::check(dish.name, Some(dish.course)).expect(dish.name);
        }
        for item in menu_items() {
            match item.target {
                SampleTarget::Page(_) => {
                    MenuItemInput::check(item.name, MenuItemKind::PageLink, Some(1), None)
                }
                SampleTarget::Internal(link) => {
                    MenuItemInput::check(item.name, MenuItemKind::InternalLink, None, Some(link))
                }
                SampleTarget::External(link) => {
                    MenuItemInput::check(item.name, MenuItemKind::ExternalLink, None, Some(link))
                }
            }
            .expect(item.name);
        }
        for (day, dishes) in canteen_days(today()).expect("a week").into_iter().zip(WEEK) {
            let slots: Vec<Option<i64>> = (1..).map(Some).take(dishes.len()).collect();
            CanteenDayInput::check(Some(day), &slots).expect("a canteen day");
        }
    }

    #[test]
    fn the_sanitiser_changes_no_body() {
        let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("the policy");
        let bodies = POSTS
            .iter()
            .map(|post| (post.title, post.body))
            .chain(PAGES.iter().map(|page| (page.title, page.body)));
        for (title, body) in bodies {
            match check_admin_write(body, sanitizer.sanitize(body), sanitizer.policy()) {
                AdminWrite::Accepted(accepted) => {
                    assert!(!accepted.changed, "{title}: {:?}", accepted.report);
                    assert_eq!(accepted.html.as_str(), body, "{title}");
                }
                other => panic!("{title}: {other:?}"),
            }
        }
    }

    #[test]
    fn every_name_that_a_record_refers_to_is_there_once() {
        let authors = once(AUTHORS.iter().map(|author| author.name));
        let labels = once(LABELS.iter().map(|label| label.name));
        let slugs = once(PAGES.iter().map(|page| page.slug));
        let dishes = once(DISHES.iter().map(|dish| dish.name));
        once(POSTS.iter().map(|post| post.title));
        once(COLLEAGUES.iter().map(|colleague| colleague.name));
        for post in POSTS {
            assert!(
                post.author.is_none_or(|name| authors.contains(name)),
                "{post:?}"
            );
            assert!(
                once(post.labels.iter().copied()).is_subset(&labels),
                "{post:?}"
            );
            // A published post needs an author (ADR 0018 §1.2).
            assert!(!post.published || post.author.is_some(), "{post:?}");
        }
        for day in WEEK {
            assert!(once(day.iter().copied()).is_subset(&dishes), "{day:?}");
        }
        let served: BTreeSet<_> = WEEK.iter().flat_map(|day| day.iter().copied()).collect();
        assert_eq!(served, dishes, "every dish is on the week's menu");
        for item in menu_items() {
            if let SampleTarget::Page(slug) = item.target {
                assert!(slugs.contains(slug), "{item:?}");
            }
        }
        // Two levels only.
        assert!(
            MENU.iter()
                .flat_map(|item| item.children)
                .all(|child| child.children.is_empty())
        );
    }

    #[test]
    fn there_is_one_of_everything_that_staging_shows() {
        assert!(POSTS.iter().any(|post| post.published && post.featured));
        assert!(POSTS.iter().any(|post| post.published && !post.featured));
        assert!(
            POSTS
                .iter()
                .any(|post| !post.published && post.author.is_none())
        );
        assert!(PAGES.iter().any(|page| page.published));
        assert!(PAGES.iter().any(|page| !page.published));
        for category in ColleagueCategory::ALL {
            assert!(
                COLLEAGUES
                    .iter()
                    .any(|colleague| colleague.category == category),
                "{category:?}"
            );
        }
        for priority in [
            NoticePriority::High,
            NoticePriority::Medium,
            NoticePriority::Low,
        ] {
            assert!(
                NOTICES.iter().any(|notice| notice.priority == priority),
                "{priority:?}"
            );
        }
        for course in [DishCourse::Soup, DishCourse::MainDish, DishCourse::Dessert] {
            assert!(
                DISHES.iter().any(|dish| dish.course == course),
                "{course:?}"
            );
        }
        assert!(MENU.iter().any(|item| !item.children.is_empty()));
        assert!(
            MENU.iter()
                .any(|item| matches!(item.target, SampleTarget::External(_)))
        );
    }

    #[test]
    fn every_name_and_link_is_recognisably_invented() {
        // The words that mark a name as invented. A name without one of them
        // could be somebody's.
        let marks = [
            "próba",
            "minta",
            "teszt",
            "képzelt",
            "kitalált",
            "fiktív",
            "helykitöltő",
        ];
        let marked = |text: &str| marks.iter().any(|mark| text.to_lowercase().contains(mark));
        for colleague in COLLEAGUES {
            assert!(marked(colleague.name), "{colleague:?}");
        }
        for author in AUTHORS {
            assert!(marked(author.name), "{author:?}");
        }
        for dish in DISHES {
            assert!(marked(dish.name), "{dish:?}");
        }
        for page in PAGES {
            assert!(marked(page.title) || marked(page.body), "{page:?}");
        }
        for post in POSTS {
            assert!(marked(post.title) || marked(post.body), "{post:?}");
        }
        // Every address is an example domain's, and nothing names production.
        let texts = POSTS
            .iter()
            .map(|post| post.body)
            .chain(PAGES.iter().map(|page| page.body))
            .chain(NOTICES.iter().filter_map(|notice| notice.link))
            .chain(MENU.iter().filter_map(|item| match item.target {
                SampleTarget::External(link) => Some(link),
                _ => None,
            }));
        for text in texts {
            assert!(!text.contains(super::super::PRODUCTION_NAME), "{text}");
            for (at, _) in text.match_indices("://") {
                assert!(text[at..].starts_with("://example.org/"), "{text}");
            }
            assert!(!text.contains('@') && !text.contains("<img"), "{text}");
        }
    }

    #[test]
    fn the_planned_counts_are_the_lists() {
        let counts = Counts::planned();
        assert_eq!(counts.published_posts + counts.drafts, POSTS.len());
        assert_eq!(counts.menu_items, 6);
        let text = counts.to_string();
        for words in [
            "3 authors",
            "4 labels",
            "6 published posts and 2 drafts",
            "4 pages",
            "6 menu items",
            "7 colleagues",
            "3 notices",
            "8 dishes",
            "5 canteen days",
        ] {
            assert!(text.contains(words), "{words}: {text}");
        }
    }

    #[test]
    fn a_day_at_the_calendars_end_is_an_error_that_names_the_clock() {
        let late = notice_end(&NOTICES[1], NaiveDate::MAX).expect_err("no such day");
        assert_eq!(
            late,
            DateError::OutOfRange {
                today: NaiveDate::MAX,
                days: 14
            }
        );
        let early = post_day(&POSTS[0], NaiveDate::MIN).expect_err("no such day");
        let week = canteen_days(NaiveDate::MIN).expect_err("no such week");
        for error in [late, early, week] {
            assert!(error.to_string().contains("correct the clock"), "{error}");
        }
    }

    proptest! {
        #[test]
        fn the_dates_fit_every_day_that_a_run_can_have(offset in 0u64..26_000) {
            // 2026 to 2097.
            let start = NaiveDate::from_ymd_opt(2026, 1, 1).expect("a day");
            let today = start + Days::new(offset);
            let days = canteen_days(today).expect("a week");
            prop_assert_eq!(days[0].weekday(), Weekday::Mon);
            prop_assert_eq!(days[4].weekday(), Weekday::Fri);
            prop_assert_eq!(days[0].iso_week(), today.iso_week());
            for post in POSTS {
                let day = post_day(post, today).expect("a day");
                prop_assert!(day <= today, "a post is never dated after the run");
            }
            for notice in NOTICES {
                let end = notice_end(notice, today).expect("an end");
                prop_assert!(end.is_none_or(|end| end.date() > today));
                // Storable: 23:59 is in no hour that a clock change skips.
                let input = NoticeInput::check(
                    notice.message,
                    notice.link,
                    Some(notice.priority),
                    end,
                );
                prop_assert!(input.is_ok(), "{:?}", input);
            }
        }
    }
}
