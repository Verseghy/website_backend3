//! The development, test and E2E seed: the one invented account and the
//! invented labels, authors, posts, pages, colleagues, events and canteen days
//! that `cargo loco db seed` creates, and the environments in which seeding may
//! run at all.
//!
//! Why it exists: the E2E suite signs in through the admin's sign-in screen,
//! and a developer who runs `cargo loco start` beside the Vite dev server
//! needs an account to sign in with. backend3 mounts no registration route
//! (ADR 0006 §4), so `Hooks::seed` (`src/app.rs`) creates this account
//! through the users model.
//!
//! The E2E suite also needs rows to list: the label list's tests page
//! through, sort and order labels (parity SHR-02, SHR-03; ADR 0020 §4). So
//! the seed also creates the invented labels of [`SEED_LABELS`] through the
//! labels model, in the same environments (recipe 1 step 11 of the project
//! skill: an E2E fixture comes from the seed, through the models). Each of
//! them also passes the rules of a label save
//! ([`super::labels::LabelInput::check`]), so the admin can edit a seeded
//! label like any other. The invented authors of [`SEED_AUTHORS`] come the
//! same way, for the author list's tests (parity AUT-01), and so do the
//! invented posts of [`SEED_POSTS`] (parity POS-L01 to POS-L03), pages of
//! [`SEED_PAGES`] (PAGE-01), colleagues of [`SEED_COLLEAGUES`] (COL-01),
//! events of [`SEED_EVENTS`] (EVT-01) and canteen days of
//! [`SEED_CANTEEN_DAYS`] with the dishes they name (CAN-01).
//!
//! The account is invented. Its name and address belong to no person
//! (`example.org` is reserved for examples, RFC 2606), and its password,
//! [`SEED_ACCOUNT`]`.password`, is published here on purpose: the E2E suite
//! types it into the sign-in screen (`admin/e2e/seed-account.ts` holds the
//! same values, and `tests/seed/mod.rs` checks that the two agree). Like the
//! compose database's `loco`/`loco`, it protects nothing: only a local
//! database ever holds the account (below). No hash of it is committed:
//! `Hooks::seed` hashes it with Argon2id when it runs, with a fresh salt.
//!
//! Where seeding runs: only in the environments whose database
//! `App::load_config` already requires to be local, development, test and
//! e2e ([`LOCAL_ONLY_ENVIRONMENTS`], ADR 0024 §4 layer 3). Never in
//! production, nor in staging, which runs the production configuration:
//! production holds no account before the cut-over import, which refuses to
//! run once `users` holds a row (data-migration.md §4.2), and its first
//! accounts come only from that import (ADR 0006 §4). A production seed would
//! leave a known account there and block the import. The maintainer accepted
//! that pre-import invariant on 2026-10-25, and ADR 0040 records the seed
//! and both refusals (research: DECISIONS R9 (D10)). The CLI pre-check
//! ([`super::cli_guard`]) refuses `db seed` in production before anything
//! loads; [`check_environment`] is the second wall, which `Hooks::seed` runs
//! on every call, whatever started it and whatever the environment is called.

use chrono::{NaiveDate, NaiveDateTime};

use super::{
    authz::Role, colleagues::ColleagueCategory, database_target::LOCAL_ONLY_ENVIRONMENTS,
    dishes::DishCourse,
};

/// The environments in which `Hooks::seed` runs: exactly those whose
/// database must be local ([`LOCAL_ONLY_ENVIRONMENTS`]). Seeding is tied to
/// that list on purpose, so the seed can only ever reach a database that the
/// database-target guard has already checked to be local.
pub const SEED_ENVIRONMENTS: &[&str] = LOCAL_ONLY_ENVIRONMENTS;

/// An account that the seed creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedAccount {
    /// The display name, `users.name`.
    pub name: &'static str,
    /// The sign-in address, `users.email`.
    pub email: &'static str,
    /// The plain-text password, which the seed hashes when it runs.
    pub password: &'static str,
    /// The roles the account holds (`user_roles`, ADR 0007 §3), written in
    /// the same transaction as the account.
    pub roles: &'static [Role],
}

/// The invented account of the development, test and E2E seed.
///
/// Its password is public and throwaway, as its text says, and at least 12
/// characters long, so the forced change of short passwords (ADR 0006 §6)
/// never applies to it. It holds the `admin` role, so it holds every
/// permission and can reach every admin screen that the E2E suite and a
/// developer open (ADR 0007 §2). Production never holds this account
/// ([`check_environment`]).
pub const SEED_ACCOUNT: SeedAccount = SeedAccount {
    name: "Próba Adminisztrátor",
    email: "seed-admin@example.org",
    password: "public-throwaway-seed-password",
    roles: &[Role::Admin],
};

/// A label that the seed creates (`labels`, parity LBL-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedLabel {
    /// The label's name, `labels.name`.
    pub name: &'static str,
    /// The label's colour, `labels.color`: `#rrggbb` in upper-case hex
    /// digits.
    pub color: &'static str,
}

/// One entry of [`SEED_LABELS`], written as a call so that rustfmt keeps
/// each label on one line.
///
/// - `name`: the label's name.
/// - `color`: its `#rrggbb` colour.
const fn label(name: &'static str, color: &'static str) -> SeedLabel {
    SeedLabel { name, color }
}

/// The invented labels of the development, test and E2E seed, in the order
/// the seed writes them, so their ids grow down the list.
///
/// The E2E suite pages through and sorts the label list over them
/// (`admin/e2e/labels.spec.ts`; `admin/e2e/seed-labels.ts` holds the same
/// values, and `tests/seed/mod.rs` checks that the two agree), so the list
/// is shaped for those checks:
///
/// - 30 labels: more than one page of the default 25 (parity SHR-02), and
///   no more than the largest page of 100, so one page shows them all;
/// - five colours, each shared by six labels, so a sort by colour has ties
///   that only the id breaks (SHR-03);
/// - ADR 0020's ten words, whose Hungarian order (`hu_icu`) no other
///   collation gives, and 20 numbered „Próbacímke” labels.
///
/// Every label also passes the rules of a label save as written
/// ([`super::labels::LabelInput::check`]: a trimmed name of 1 to
/// [`super::labels::NAME_MAX_CHARS`] characters, a `#rrggbb` colour), so
/// an edit that changes nothing saves it unchanged instead of answering
/// `422` (parity LBL-02, SHR-13).
///
/// Every name is invented and belongs to no person or real label.
pub const SEED_LABELS: &[SeedLabel] = &[
    label("ábra", "#1E88E5"),
    label("alma", "#43A047"),
    label("cukor", "#E53935"),
    label("csiga", "#FDD835"),
    label("olló", "#8E24AA"),
    label("óra", "#1E88E5"),
    label("öröm", "#43A047"),
    label("őz", "#E53935"),
    label("zúgó", "#FDD835"),
    label("zsák", "#8E24AA"),
    label("Próbacímke 01", "#1E88E5"),
    label("Próbacímke 02", "#43A047"),
    label("Próbacímke 03", "#E53935"),
    label("Próbacímke 04", "#FDD835"),
    label("Próbacímke 05", "#8E24AA"),
    label("Próbacímke 06", "#1E88E5"),
    label("Próbacímke 07", "#43A047"),
    label("Próbacímke 08", "#E53935"),
    label("Próbacímke 09", "#FDD835"),
    label("Próbacímke 10", "#8E24AA"),
    label("Próbacímke 11", "#1E88E5"),
    label("Próbacímke 12", "#43A047"),
    label("Próbacímke 13", "#E53935"),
    label("Próbacímke 14", "#FDD835"),
    label("Próbacímke 15", "#8E24AA"),
    label("Próbacímke 16", "#1E88E5"),
    label("Próbacímke 17", "#43A047"),
    label("Próbacímke 18", "#E53935"),
    label("Próbacímke 19", "#FDD835"),
    label("Próbacímke 20", "#8E24AA"),
];

/// An author that the seed creates (`authors`, parity AUT-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedAuthor {
    /// The author's name, `authors.name`.
    pub name: &'static str,
    /// The short description, `authors.description`; `None` for none.
    pub description: Option<&'static str>,
    /// The stored image value, `authors.image`: a file name in
    /// `authors_images/`; `None` for none. The seed writes no file.
    pub image: Option<&'static str>,
}

/// One entry of [`SEED_AUTHORS`], written as a call so that rustfmt keeps
/// each author on one line.
///
/// - `name`: the author's name.
/// - `description`: its short description, if any.
/// - `image`: its stored image value, if any.
const fn author(
    name: &'static str,
    description: Option<&'static str>,
    image: Option<&'static str>,
) -> SeedAuthor {
    SeedAuthor {
        name,
        description,
        image,
    }
}

/// The invented authors of the development, test and E2E seed, in the order
/// the seed writes them, so their ids grow down the list.
///
/// The E2E suite sorts and searches the author list over them
/// (`admin/e2e/authors.spec.ts`; `admin/e2e/seed-authors.ts` holds the same
/// values, and `tests/seed/mod.rs` checks that the two agree). Their names
/// are in neither the Hungarian nor the byte order, two share a description,
/// so a sort by it has a tie that only the id breaks (SHR-03), and one has
/// an image. The E2E test writes that image's file itself; anywhere else the
/// list shows it as a missing image.
///
/// Every name is an invented club's and belongs to no person.
pub const SEED_AUTHORS: &[SeedAuthor] = &[
    author("Zsák szakkör", None, None),
    author("Csiga szakkör", Some("Kitalált diákok"), None),
    author("Ábra szakkör", None, Some(SEED_AUTHOR_IMAGE)),
    author("Cukor szakkör", Some("Kitalált diákok"), None),
    author("Őz szakkör", Some("Kitalált öregdiákok"), None),
    author("Olló szakkör", None, None),
];

/// The stored image value of the one seed author with an image, in the shape
/// an upload stores (`media_rules::is_entity_image_name`).
const SEED_AUTHOR_IMAGE: &str = "0123456789abcdef0123456789abcdef.png";

/// A post that the seed creates (`posts`, parity POS-L01). A published one
/// also gets the index image [`SEED_POST_IMAGE`], which a published post
/// must have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedPost {
    /// The title, `posts.title`.
    pub title: &'static str,
    /// The name of the author, one of [`SEED_AUTHORS`]; `None` for a draft
    /// without one.
    pub author: Option<&'static str>,
    /// The calendar day, `posts.date`; `None` for a draft without one.
    pub date: Option<NaiveDate>,
    /// `posts.featured`.
    pub featured: bool,
    /// `posts.published`; `false` for a draft.
    pub published: bool,
}

/// One entry of [`SEED_POSTS`], with its date as plain numbers.
///
/// - `title`: the title.
/// - `author`: the author's name, if any.
/// - `date`: the year, month and day, if any.
/// - `featured`: whether it is featured.
/// - `published`: whether it is published.
const fn post(
    title: &'static str,
    author: Option<&'static str>,
    date: Option<(i32, u32, u32)>,
    featured: bool,
    published: bool,
) -> SeedPost {
    SeedPost {
        title,
        author,
        date: match date {
            Some((year, month, day)) => NaiveDate::from_ymd_opt(year, month, day),
            None => None,
        },
        featured,
        published,
    }
}

/// The colour of every seed post, `posts.color`.
pub const SEED_POST_COLOR: &str = "#1E88E5";

/// The stored index image of the published seed posts, in the shape an
/// upload stores. The seed writes no file.
pub const SEED_POST_IMAGE: &str = "index/fedcba9876543210fedcba9876543210.png";

/// The invented posts of the development, test and E2E seed, in the order
/// the seed writes them, so their ids grow down the list.
///
/// The E2E suite lists, searches and filters the post list over them
/// (`admin/e2e/posts.spec.ts`; `admin/e2e/seed-posts.ts` holds the same
/// values, and `tests/seed/mod.rs` checks that the two agree). Their dates
/// are in no order, two posts share one, so that only the id orders them
/// (SHR-03), and one draft has none (POS-L03). The E2E test writes the file
/// of their image itself; anywhere else the list shows a missing image.
///
/// Every title is invented.
pub const SEED_POSTS: &[SeedPost] = &[
    post(
        "Keltezetlen próbahír",
        Some("Olló szakkör"),
        None,
        false,
        false,
    ),
    post(
        "Őszi próbahír",
        Some("Csiga szakkör"),
        Some((2026, 10, 24)),
        true,
        true,
    ),
    post(
        "Téli próbahír",
        Some("Őz szakkör"),
        Some((2026, 12, 1)),
        false,
        true,
    ),
    post(
        "Esős próbahír",
        Some("Csiga szakkör"),
        Some((2026, 10, 24)),
        false,
        true,
    ),
    post("Készülő próbahír", None, Some((2026, 11, 15)), false, false),
];

/// A page that the seed creates (`pages`, parity PAGE-01). Its slug is the
/// one that its title gives (`super::slug`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedPage {
    /// The title, `pages.title`.
    pub title: &'static str,
    /// The internal note, `pages.internal_note`; `None` for none.
    pub internal_note: Option<&'static str>,
    /// `pages.published`; `false` for a hidden page.
    pub published: bool,
}

/// One entry of [`SEED_PAGES`], written as a call so that rustfmt keeps each
/// page on one line.
///
/// - `title`: the title.
/// - `internal_note`: the internal note, if any.
/// - `published`: whether it is published.
const fn page(
    title: &'static str,
    internal_note: Option<&'static str>,
    published: bool,
) -> SeedPage {
    SeedPage {
        title,
        internal_note,
        published,
    }
}

/// The invented pages of the development, test and E2E seed, in the order
/// the seed writes them, so their ids grow down the list.
///
/// The E2E suite lists, sorts, searches and filters the page list over them
/// (`admin/e2e/pages.spec.ts`; `admin/e2e/seed-pages.ts` holds the same
/// values with each page's slug, and `tests/seed/mod.rs` checks that the two
/// agree). Their titles are in no order, two of them give the same slug, so
/// that the second page gets a number (ADR 0018 §2.3), and one page has an
/// internal note with a word that no title holds.
///
/// Every title and note is invented.
pub const SEED_PAGES: &[SeedPage] = &[
    page("Őszi próbaoldal", None, true),
    page("Csengős próbaoldal", Some("Kitalált jegyzet"), true),
    page("Őszi próbaoldal?", None, false),
    page("Cukros próbaoldal", None, true),
];

/// A colleague that the seed creates (`colleagues`, parity COL-01). Its
/// subjects, roles and awards stay empty: the list does not show them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedColleague {
    /// The name, `colleagues.name`, a `Dr. ` prefix included.
    pub name: &'static str,
    /// The jobs, `colleagues.jobs`; `None` for none.
    pub jobs: Option<&'static str>,
    /// The stored image value, `colleagues.image`: a file name in
    /// `colleagues_images/`; `None` for none. The seed writes no file.
    pub image: Option<&'static str>,
    /// The heading of the public page, `colleagues.category`.
    pub category: ColleagueCategory,
}

/// One entry of [`SEED_COLLEAGUES`].
///
/// - `name`: the name.
/// - `jobs`: the jobs, if any.
/// - `image`: the stored image value, if any.
/// - `category`: the heading.
const fn colleague(
    name: &'static str,
    jobs: Option<&'static str>,
    image: Option<&'static str>,
    category: ColleagueCategory,
) -> SeedColleague {
    SeedColleague {
        name,
        jobs,
        image,
        category,
    }
}

/// The invented colleagues of the development, test and E2E seed, in the
/// order the seed writes them, so their ids grow down the list.
///
/// The E2E suite sorts and searches the colleague list over them
/// (`admin/e2e/colleagues.spec.ts`; `admin/e2e/seed-colleagues.ts` holds the
/// same values, and `tests/seed/mod.rs` checks that the two agree). Their
/// names are in neither the Hungarian nor the byte order. Two start with the
/// exact `Dr. ` that the name order leaves out (ADR 0020 §4), one of them
/// under the last letter, so that it comes last only once the prefix is left
/// out, and one with `dr. `, which the order keeps. Two jobs share a word
/// with an accent for the search, one colleague has no jobs, each category
/// has a colleague, and one has an image. The E2E test writes that image's
/// file itself; anywhere else the list shows it as a missing image.
///
/// Every name is invented: a word of ADR 0020's ten and `Próba`, which
/// belongs to no person.
pub const SEED_COLLEAGUES: &[SeedColleague] = &[
    colleague(
        "Zúgó Próba",
        Some("Portás"),
        None,
        ColleagueCategory::Maintenance,
    ),
    colleague(
        "Dr. Csiga Próba",
        Some("Igazgató"),
        Some(SEED_COLLEAGUE_IMAGE),
        ColleagueCategory::Management,
    ),
    colleague(
        "Őz Próba",
        Some("Óraadó tanár"),
        None,
        ColleagueCategory::Lecturers,
    ),
    colleague(
        "dr. Olló Próba",
        Some("Igazgatóhelyettes"),
        None,
        ColleagueCategory::Management,
    ),
    colleague("Ábra Próba", None, None, ColleagueCategory::Administration),
    colleague(
        "Dr. Zsák Próba",
        Some("Matematikatanár"),
        None,
        ColleagueCategory::Teachers,
    ),
    colleague(
        "Cukor Próba",
        Some("Fizikatanár"),
        None,
        ColleagueCategory::Teachers,
    ),
];

/// The stored image value of the one seed colleague with an image, in the
/// shape an upload stores (`media_rules::is_entity_image_name`), which the
/// E2E test writes into `colleagues_images/`.
pub const SEED_COLLEAGUE_IMAGE: &str = "00112233445566778899aabbccddeeff.png";

/// An event that the seed creates (`events`, parity EVT-01). Its start and
/// end are Europe/Budapest wall times, which the seed converts to the stored
/// instants through `budapest::wall_to_instant`, as every event write does
/// (ADR 0010 point 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedEvent {
    /// The title, `events.title`.
    pub title: &'static str,
    /// The description, `events.description`; `None` for none.
    pub description: Option<&'static str>,
    /// The colour, `events.color`, `#rrggbb`.
    pub color: &'static str,
    /// The start, `events.starts_at`, as a Budapest wall time.
    pub starts_at: NaiveDateTime,
    /// The end, `events.ends_at`, as a Budapest wall time.
    pub ends_at: NaiveDateTime,
}

/// A wall time of [`SEED_EVENTS`], from plain numbers.
///
/// - `year`, `month`, `day`, `hour`, `minute`, `second`: its parts.
///
/// # Panics
///
/// For parts that name no date and time. It only ever runs while the
/// compiler evaluates [`SEED_EVENTS`], so a wrong literal fails the build.
const fn wall(
    (year, month, day, hour, minute, second): (i32, u32, u32, u32, u32, u32),
) -> NaiveDateTime {
    match NaiveDate::from_ymd_opt(year, month, day) {
        Some(date) => match date.and_hms_opt(hour, minute, second) {
            Some(wall) => wall,
            None => panic!("a seed event's time of day is not a time"),
        },
        None => panic!("a seed event's day is not in the calendar"),
    }
}

/// One entry of [`SEED_EVENTS`], with its wall times as plain numbers.
///
/// - `title`: the title.
/// - `description`: the description, if any.
/// - `color`: the colour.
/// - `starts_at`: the start's year, month, day, hour, minute and second.
/// - `ends_at`: the end's, in the same order.
const fn event(
    title: &'static str,
    description: Option<&'static str>,
    color: &'static str,
    starts_at: (i32, u32, u32, u32, u32, u32),
    ends_at: (i32, u32, u32, u32, u32, u32),
) -> SeedEvent {
    SeedEvent {
        title,
        description,
        color,
        starts_at: wall(starts_at),
        ends_at: wall(ends_at),
    }
}

/// The invented events of the development, test and E2E seed, in the order
/// the seed writes them, so their ids grow down the list.
///
/// The E2E suite sorts and searches the event list over them
/// (`admin/e2e/events.spec.ts`; `admin/e2e/seed-events.ts` holds the same
/// values, and `tests/seed/mod.rs` checks that the two agree). Their starts
/// are in no order, two events start at the same instant, so that only the
/// id orders them (SHR-03), and their titles are in neither the Hungarian
/// nor the byte order (ADR 0020 §4). Some start in summer time and some in
/// winter time, so a list that showed a wall time an hour off would show
/// it; one is a whole-day event, 00:00 to 23:59 (parity EVT-03), and has no
/// description; one lasts three days; and two descriptions share a word
/// with accents for the search.
///
/// Every title and description is invented.
pub const SEED_EVENTS: &[SeedEvent] = &[
    event(
        "Csillagászati próbaest",
        Some("Távcsöves bemutató az udvaron"),
        "#1E88E5",
        (2026, 10, 24, 19, 0, 0),
        (2026, 10, 24, 21, 30, 0),
    ),
    event(
        "Zsákbamacska próbavásár",
        Some("Jótékonysági vásár az aulában"),
        "#E53935",
        (2027, 2, 15, 8, 0, 0),
        (2027, 2, 15, 12, 0, 0),
    ),
    event(
        "Őszi próbatúra",
        Some("Háromnapos kirándulás"),
        "#FDD835",
        (2026, 10, 24, 19, 0, 0),
        (2026, 10, 26, 18, 0, 0),
    ),
    event(
        "Cukrászati próbanap",
        None,
        "#43A047",
        (2026, 12, 1, 0, 0, 0),
        (2026, 12, 1, 23, 59, 0),
    ),
    event(
        "Ábra-próbaverseny",
        Some("Rajzverseny az aulában"),
        "#8E24AA",
        (2026, 7, 1, 8, 0, 0),
        (2026, 7, 1, 12, 0, 0),
    ),
    event(
        "Zúgó próbakoncert",
        Some("A kórus téli koncertje"),
        "#00897B",
        (2026, 12, 18, 17, 0, 0),
        (2026, 12, 18, 19, 0, 0),
    ),
];

/// A dish of a seed canteen day (`dishes`, parity DSH-01, DSH-02): its name
/// and its course. The seed creates it unless a live dish already has the
/// name and the course, and then uses that one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedDish {
    /// The name, `dishes.name`.
    pub name: &'static str,
    /// The course, `dishes.course`.
    pub course: DishCourse,
}

/// A canteen day that the seed creates (`canteen_days`, parity CAN-01). Its
/// date is a calendar day, which the seed stores as the instant of its
/// Europe/Budapest midnight through `budapest::date_to_stored_midnight`, as
/// every write of a day does (ADR 0010 point 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedCanteenDay {
    /// The day, `canteen_days.date`.
    pub date: NaiveDate,
    /// The day's dishes, in the order of its slots
    /// (`canteen_day_dishes.position` 0, 1, 2; ADR 0018 §4.1).
    pub dishes: &'static [SeedDish],
}

/// A dish of [`SEED_CANTEEN_DAYS`].
///
/// - `name`: its name.
/// - `course`: its course.
const fn dish(name: &'static str, course: DishCourse) -> SeedDish {
    SeedDish { name, course }
}

/// One entry of [`SEED_CANTEEN_DAYS`], with its date as plain numbers.
///
/// - `(year, month, day)`: the calendar day.
/// - `dishes`: its dishes, in slot order.
///
/// # Panics
///
/// For numbers that name no day. It only ever runs while the compiler
/// evaluates [`SEED_CANTEEN_DAYS`], so a wrong literal fails the build.
const fn canteen_day(
    (year, month, day): (i32, u32, u32),
    dishes: &'static [SeedDish],
) -> SeedCanteenDay {
    match NaiveDate::from_ymd_opt(year, month, day) {
        Some(date) => SeedCanteenDay { date, dishes },
        None => panic!("a seed canteen day is not in the calendar"),
    }
}

/// The invented canteen days of the development, test and E2E seed, in the
/// order the seed writes them, so their ids grow down the list, with the
/// invented dishes they name.
///
/// The E2E suite lists them (`admin/e2e/canteen-days.spec.ts`;
/// `admin/e2e/seed-canteen-days.ts` holds the same values, and
/// `tests/seed/mod.rs` checks that the two agree). The week view's test,
/// `admin/e2e/canteen-weeks.spec.ts`, reads three weeks of them: 2026-W53
/// holds no day of the list, 2027-W01 only its Monday, 2027-01-04, and
/// 2026-W43 the Saturday 2026-10-24 with exactly its soup and main dish, so
/// a day added in one of those weeks changes what that test expects.
///
/// Their dates are in neither the date order nor its reverse, so only the
/// server's sort by date orders them. Some are in summer time and some in
/// winter time, so a list that took the day of the stored instant in another
/// zone than Budapest's would show some a day early. One is a Saturday, a
/// school day that the single-day form keeps (ADR 0018 §4.5), and one has two
/// main dishes, whose slots put a soup between them, so the list's grouping
/// by course has to keep their slot order (ADR 0018 §4.1). The later of the
/// two is a dish that an earlier day of the list created, so its id is the
/// lower one: a list that ordered them by id would show them the other way
/// round. One day has only two dishes. Two dishes are on two days each, as
/// the canteen reuses its dishes.
///
/// Every dish is invented for the seed, a plausible school menu.
pub const SEED_CANTEEN_DAYS: &[SeedCanteenDay] = &[
    canteen_day(
        (2026, 9, 1),
        &[
            dish("Gulyásleves", DishCourse::Soup),
            dish("Lencsefőzelék", DishCourse::MainDish),
            dish("Palacsinta", DishCourse::Dessert),
        ],
    ),
    canteen_day(
        (2026, 12, 14),
        &[
            dish("Rakott krumpli", DishCourse::MainDish),
            dish("Zöldborsóleves", DishCourse::Soup),
            dish("Lencsefőzelék", DishCourse::MainDish),
        ],
    ),
    canteen_day(
        (2027, 1, 4),
        &[
            dish("Paprikás csirke", DishCourse::MainDish),
            dish("Gulyásleves", DishCourse::Soup),
            dish("Somlói galuska", DishCourse::Dessert),
        ],
    ),
    canteen_day(
        (2026, 10, 24),
        &[
            dish("Húsleves", DishCourse::Soup),
            dish("Túrós csusza", DishCourse::MainDish),
        ],
    ),
    canteen_day(
        (2026, 3, 30),
        &[
            dish("Bableves", DishCourse::Soup),
            dish("Mákos tészta", DishCourse::MainDish),
            dish("Gyümölcsjoghurt", DishCourse::Dessert),
        ],
    ),
];

/// Why `Hooks::seed` refused to run. The `Display` text is the message the
/// operator or developer sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedRefusal {
    /// The environment name the seed was asked to run in.
    pub environment: String,
}

impl core::fmt::Display for SeedRefusal {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            formatter,
            "Refusing to seed: the environment is {:?}, and backend3 seeds only {}. The seed \
             creates the development and E2E account, whose password is published. Production \
             holds no account before the cut-over import, which refuses to run once `users` \
             holds a row, and its first accounts come only from that import (ADR 0040, \
             data-migration.md §4.2). To seed a local \
             database, run `db seed` with LOCO_ENV set to one of those environments.",
            self.environment,
            SEED_ENVIRONMENTS.join(", ")
        )
    }
}

impl core::error::Error for SeedRefusal {}

/// Checks that seeding may run in `environment`.
///
/// - `environment`: the environment name as Loco resolved it, for example
///   `e2e` or `production`. The comparison is exact, as Loco's own is, so
///   `Production` or `e2e ` is an unknown environment and is refused.
///
/// # Errors
///
/// Returns a [`SeedRefusal`] for every environment that is not in
/// [`SEED_ENVIRONMENTS`].
pub fn check_environment(environment: &str) -> Result<(), SeedRefusal> {
    if SEED_ENVIRONMENTS.contains(&environment) {
        Ok(())
    } else {
        Err(SeedRefusal {
            environment: environment.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::email_address;

    #[test]
    fn seeds_the_three_local_environments() {
        for environment in ["development", "test", "e2e"] {
            assert_eq!(check_environment(environment), Ok(()), "{environment}");
        }
    }

    #[test]
    fn refuses_production_staging_and_every_other_name() {
        for environment in [
            "production",
            "staging",
            "Production",
            "E2E",
            "e2e ",
            " test",
            "dev",
            "",
        ] {
            assert_eq!(
                check_environment(environment),
                Err(SeedRefusal {
                    environment: environment.to_owned()
                }),
                "{environment:?}"
            );
        }
    }

    #[test]
    fn the_seed_environments_are_the_local_only_ones() {
        assert_eq!(SEED_ENVIRONMENTS, ["development", "test", "e2e"]);
        assert!(!SEED_ENVIRONMENTS.contains(&"production"));
    }

    #[test]
    fn the_message_names_the_environment_the_reason_and_the_fix() {
        let message = check_environment("production")
            .expect_err("refused")
            .to_string();
        assert!(
            message.starts_with("Refusing to seed: the environment is \"production\""),
            "{message}"
        );
        assert!(
            message.contains("seeds only development, test, e2e"),
            "{message}"
        );
        assert!(message.contains("cut-over import"), "{message}");
        assert!(message.contains("ADR 0040"), "{message}");
        assert!(message.contains("LOCO_ENV"), "{message}");
        // The name is quoted, so an empty or padded name stays visible.
        let message = check_environment("").expect_err("refused").to_string();
        assert!(message.contains("environment is \"\","), "{message}");
    }

    #[test]
    fn the_seed_account_is_a_storable_invented_account() {
        assert_ne!(SEED_ACCOUNT.name.trim(), "");
        assert!(email_address::can_be_an_accounts(SEED_ACCOUNT.email));
        assert!(
            SEED_ACCOUNT.email.ends_with("@example.org"),
            "an address of the RFC 2606 example domain, which belongs to no person"
        );
        // ADR 0006 §6: 12 to 128 characters, so no forced change applies.
        let length = SEED_ACCOUNT.password.chars().count();
        assert!((12..=128).contains(&length), "{length}");
        assert!(SEED_ACCOUNT.password.contains("public"));
    }

    #[test]
    fn the_seed_account_is_an_admin_with_every_permission() {
        // The E2E suite and a local developer reach every admin screen with
        // it, whatever permission a screen needs (ADR 0007 §2).
        assert_eq!(SEED_ACCOUNT.roles, [Role::Admin]);
        assert!(crate::domain::authz::is_admin(
            SEED_ACCOUNT.roles.iter().copied()
        ));
        assert_eq!(
            crate::domain::authz::effective_permissions(SEED_ACCOUNT.roles.iter().copied(), [])
                .len(),
            crate::domain::authz::Permission::ALL.len()
        );
    }

    /// Whether `color` is `#rrggbb` in upper-case hex digits, a colour the
    /// `labels` table's CHECK accepts written one way only, so that two
    /// seed labels share a colour exactly when their text is equal.
    fn is_upper_hex_colour(color: &str) -> bool {
        color.len() == 7
            && color.starts_with('#')
            && color[1..]
                .chars()
                .all(|digit| digit.is_ascii_digit() || ('A'..='F').contains(&digit))
    }

    #[test]
    fn the_seed_labels_are_storable_and_named_once() {
        let mut names = std::collections::BTreeSet::new();
        for label in SEED_LABELS {
            assert_eq!(label.name.trim(), label.name, "{label:?}");
            assert!(!label.name.is_empty(), "{label:?}");
            assert!(is_upper_hex_colour(label.color), "{label:?}");
            // The live labels' unique index is on lower(name) (labels
            // migration), so no two names may differ only in case.
            assert!(names.insert(label.name.to_lowercase()), "{label:?}");
        }
    }

    #[test]
    fn every_seed_label_passes_the_label_save_rules_unchanged() {
        // The admin saves a seeded label through the same rules as any other
        // (`LabelInput::check`, parity LBL-02, SHR-13). A seed label that
        // broke them would answer `422` to an edit that changes nothing, and
        // one that the check rewrites (trims) would change on that save.
        for label in SEED_LABELS {
            let checked = crate::domain::labels::LabelInput::check(label.name, label.color);
            assert_eq!(
                checked.as_ref().map(|input| (input.name(), input.color())),
                Ok((label.name, label.color)),
                "{label:?}"
            );
        }
    }

    #[test]
    fn the_seed_labels_fill_more_than_one_default_page_and_fit_on_the_largest() {
        // The list contract's sizes (domain::list_query, parity SHR-02).
        let default_page = usize::from(crate::domain::list_query::DEFAULT_PER_PAGE);
        let largest_page = crate::domain::list_query::PAGE_SIZES
            .into_iter()
            .map(usize::from)
            .max()
            .expect("page sizes");
        assert!(SEED_LABELS.len() > default_page, "{}", SEED_LABELS.len());
        assert!(SEED_LABELS.len() <= largest_page, "{}", SEED_LABELS.len());
    }

    #[test]
    fn every_seed_colour_is_shared_so_a_colour_sort_has_ties() {
        // SHR-03: a sort by colour has ties, which only the id breaks.
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        for label in SEED_LABELS {
            *counts.entry(label.color).or_default() += 1;
        }
        assert!(counts.len() > 1, "{counts:?}");
        assert!(counts.values().all(|&count| count >= 2), "{counts:?}");
    }

    #[test]
    fn the_seed_labels_hold_adr_0020s_ten_words() {
        // ADR 0020, "Ordering of the same ten words": the order only `hu`
        // gives, which the E2E suite checks on the label list.
        for word in [
            "ábra", "alma", "cukor", "csiga", "olló", "óra", "öröm", "őz", "zúgó", "zsák",
        ] {
            assert!(SEED_LABELS.iter().any(|label| label.name == word), "{word}");
        }
    }

    #[test]
    fn the_seed_authors_fit_the_author_lists_tests() {
        let mut names = std::collections::BTreeSet::new();
        let mut descriptions = std::collections::BTreeMap::<&str, usize>::new();
        for author in SEED_AUTHORS {
            assert_eq!(author.name.trim(), author.name, "{author:?}");
            assert!(names.insert(author.name), "{author:?}");
            if let Some(description) = author.description {
                *descriptions.entry(description).or_default() += 1;
            }
        }
        // A sort by description has a tie, and more than one value to order.
        assert!(descriptions.len() > 1, "{descriptions:?}");
        assert!(
            descriptions.values().any(|&count| count > 1),
            "{descriptions:?}"
        );
        let images: Vec<&str> = SEED_AUTHORS
            .iter()
            .filter_map(|author| author.image)
            .collect();
        assert_eq!(images, [SEED_AUTHOR_IMAGE]);
        assert!(crate::domain::media_rules::is_entity_image_name(
            SEED_AUTHOR_IMAGE
        ));
    }

    #[test]
    fn the_seed_posts_are_storable_and_fit_the_post_lists_tests() {
        let mut titles = std::collections::BTreeSet::new();
        for post in SEED_POSTS {
            assert!(titles.insert(post.title), "{post:?}");
            let known = |name| SEED_AUTHORS.iter().any(|author| author.name == name);
            assert!(post.author.is_none_or(known), "{post:?}");
            // The checks of the `posts` table on a published post.
            assert!(
                !post.published || (post.author.is_some() && post.date.is_some()),
                "{post:?}"
            );
        }
        assert!(is_upper_hex_colour(SEED_POST_COLOR));
        let image = SEED_POST_IMAGE.strip_prefix("index/").expect("index/");
        assert!(crate::domain::media_rules::is_entity_image_name(image));
        // A shared date, and a draft without one.
        let dates: std::collections::BTreeSet<_> =
            SEED_POSTS.iter().map(|post| post.date).collect();
        assert!(dates.len() < SEED_POSTS.len() && dates.contains(&None));
    }

    #[test]
    fn the_seed_pages_are_storable_and_fit_the_page_lists_tests() {
        let mut titles = std::collections::BTreeSet::new();
        let mut slugs = std::collections::BTreeSet::new();
        for page in SEED_PAGES {
            assert_eq!(page.title.trim(), page.title, "{page:?}");
            assert!(titles.insert(page.title), "{page:?}");
            slugs.insert(crate::domain::slug::generate(page.title, &[].into()));
        }
        // Two titles give one slug, and both states are there.
        assert_eq!(slugs.len(), titles.len() - 1);
        assert!(SEED_PAGES.iter().any(|page| page.published));
        assert!(SEED_PAGES.iter().any(|page| !page.published));
    }

    #[test]
    fn the_seed_colleagues_fit_the_colleague_lists_tests() {
        use crate::domain::colleagues::NAME_ORDER_PREFIX;
        let mut names = std::collections::BTreeSet::new();
        for colleague in SEED_COLLEAGUES {
            assert_eq!(colleague.name.trim(), colleague.name, "{colleague:?}");
            assert!(names.insert(colleague.name), "{colleague:?}");
        }
        // Two with the prefix that the order leaves out, one of them under
        // the last letter, and one with the lower-case `dr. ` that it keeps.
        let prefixed: Vec<&str> = SEED_COLLEAGUES
            .iter()
            .filter_map(|colleague| colleague.name.strip_prefix(NAME_ORDER_PREFIX))
            .collect();
        assert_eq!(prefixed.len(), 2, "{prefixed:?}");
        assert!(prefixed.iter().any(|name| name.starts_with("Zs")));
        assert_eq!(
            SEED_COLLEAGUES
                .iter()
                .filter(|colleague| colleague.name.starts_with("dr. "))
                .count(),
            1
        );
        // Every heading, a colleague without jobs, and two jobs that share
        // the accented word the search finds without its accent.
        for category in ColleagueCategory::ALL {
            assert!(
                SEED_COLLEAGUES
                    .iter()
                    .any(|colleague| colleague.category == category),
                "{category:?}"
            );
        }
        assert!(
            SEED_COLLEAGUES
                .iter()
                .any(|colleague| colleague.jobs.is_none())
        );
        assert_eq!(
            SEED_COLLEAGUES
                .iter()
                .filter(|colleague| colleague.jobs.is_some_and(|jobs| jobs.contains("Igazgató")))
                .count(),
            2
        );
        let images: Vec<&str> = SEED_COLLEAGUES
            .iter()
            .filter_map(|colleague| colleague.image)
            .collect();
        assert_eq!(images, [SEED_COLLEAGUE_IMAGE]);
        assert!(crate::domain::media_rules::is_entity_image_name(
            SEED_COLLEAGUE_IMAGE
        ));
    }

    #[test]
    fn the_seed_events_are_storable_and_fit_the_event_lists_tests() {
        use chrono::{NaiveTime, Offset, TimeZone};

        use crate::domain::{budapest, input::is_color};

        let mut titles = std::collections::BTreeSet::new();
        let mut starts = std::collections::BTreeSet::new();
        let mut offsets = std::collections::BTreeSet::new();
        for event in SEED_EVENTS {
            assert_eq!(event.title.trim(), event.title, "{event:?}");
            assert!(titles.insert(event.title), "{event:?}");
            assert!(is_color(event.color), "{event:?}");
            // The checks of the `events` table: both wall times have an
            // instant, and the end is not before the start.
            let start = budapest::wall_to_instant(event.starts_at).expect("a start");
            let end = budapest::wall_to_instant(event.ends_at).expect("an end");
            assert!(end >= start, "{event:?}");
            starts.insert(start);
            offsets.insert(
                budapest::ZONE
                    .offset_from_utc_datetime(&start.naive_utc())
                    .fix()
                    .local_minus_utc(),
            );
        }
        // Two share a start; summer time and winter time are both there.
        assert_eq!(starts.len(), SEED_EVENTS.len() - 1);
        assert_eq!(offsets, [3600, 7200].into());
        // A whole-day event, 00:00 to 23:59 of one day, without a
        // description (EVT-03).
        let midnight = NaiveTime::MIN;
        let last_minute = NaiveTime::from_hms_opt(23, 59, 0).expect("23:59");
        assert!(SEED_EVENTS.iter().any(|event| {
            event.starts_at.time() == midnight
                && event.ends_at == event.starts_at.date().and_time(last_minute)
                && event.description.is_none()
        }));
        // Two descriptions share the word the search finds without accents.
        assert_eq!(
            SEED_EVENTS
                .iter()
                .filter(|event| event
                    .description
                    .is_some_and(|text| text.contains("aulában")))
                .count(),
            2
        );
    }

    #[test]
    fn the_seed_canteen_days_are_storable_and_fit_the_canteen_lists_tests() {
        use std::collections::{BTreeMap, BTreeSet};

        use chrono::{Datelike, Offset, TimeZone, Weekday};

        use crate::domain::{budapest, dishes::DishInput};

        let mut dates = BTreeSet::new();
        let mut offsets = BTreeSet::new();
        let mut courses_of_name = BTreeMap::new();
        for day in SEED_CANTEEN_DAYS {
            // One live day per date (ADR 0018 §4.1), each with a midnight
            // that backend3 stores.
            assert!(dates.insert(day.date), "{day:?}");
            let midnight = budapest::date_to_stored_midnight(day.date).expect("storable");
            offsets.insert(
                budapest::ZONE
                    .offset_from_utc_datetime(&midnight.naive_utc())
                    .fix()
                    .local_minus_utc(),
            );
            // 2 or 3 dishes (CAN-02), each at most once a day (the join
            // table's primary key), and each a dish the dish form would save.
            assert!((2..=3).contains(&day.dishes.len()), "{day:?}");
            let names: BTreeSet<_> = day.dishes.iter().map(|dish| dish.name).collect();
            assert_eq!(names.len(), day.dishes.len(), "{day:?}");
            for dish in day.dishes {
                DishInput::check(dish.name, Some(dish.course)).expect("a valid dish");
                // A name names one dish of the seed: one course.
                assert_eq!(
                    *courses_of_name.entry(dish.name).or_insert(dish.course),
                    dish.course,
                    "{dish:?}"
                );
            }
        }
        // Neither in date order nor in its reverse.
        let written: Vec<_> = SEED_CANTEEN_DAYS.iter().map(|day| day.date).collect();
        let mut ordered = written.clone();
        ordered.sort_unstable();
        assert_ne!(written, ordered);
        ordered.reverse();
        assert_ne!(written, ordered);
        // Summer time and winter time are both there, and so is a Saturday.
        assert_eq!(offsets, [3600, 7200].into());
        assert!(
            SEED_CANTEEN_DAYS
                .iter()
                .any(|day| day.date.weekday() == Weekday::Sat)
        );
        // A day with two main dishes on either side of its soup, a day with
        // two dishes, and a dish on two days.
        let (index, two_mains) = SEED_CANTEEN_DAYS
            .iter()
            .enumerate()
            .find(|(_, day)| {
                let courses: Vec<_> = day.dishes.iter().map(|dish| dish.course).collect();
                courses == [DishCourse::MainDish, DishCourse::Soup, DishCourse::MainDish]
            })
            .expect("a day with two main dishes");
        // The seed creates a day's missing dishes in slot order, day by day,
        // so the later main dish has the lower id only when an earlier day
        // created it and the earlier one is new: then neither the list's E2E
        // test nor the seed's own can pass with the dishes ordered by id.
        let earlier: Vec<_> = SEED_CANTEEN_DAYS[..index]
            .iter()
            .flat_map(|day| day.dishes)
            .collect();
        assert!(earlier.contains(&&two_mains.dishes[2]), "{two_mains:?}");
        assert!(!earlier.contains(&&two_mains.dishes[0]), "{two_mains:?}");
        assert!(SEED_CANTEEN_DAYS.iter().any(|day| day.dishes.len() == 2));
        let uses = SEED_CANTEEN_DAYS.iter().flat_map(|day| day.dishes).count();
        assert!(courses_of_name.len() < uses);
    }

    proptest! {
        #[test]
        fn only_the_listed_names_are_seeded(environment in any::<String>()) {
            let allowed = SEED_ENVIRONMENTS.contains(&environment.as_str());
            match check_environment(&environment) {
                Ok(()) => prop_assert!(allowed),
                Err(refusal) => {
                    prop_assert!(!allowed);
                    prop_assert_eq!(refusal.environment, environment);
                }
            }
        }

        #[test]
        fn a_changed_letter_is_refused(
            index in 0usize..3,
            position in 0usize..11,
            letter in proptest::char::range('A', 'z'),
        ) {
            let name = SEED_ENVIRONMENTS[index];
            let position = position % name.len();
            let mut changed: Vec<char> = name.chars().collect();
            prop_assume!(changed[position] != letter);
            changed[position] = letter;
            let changed: String = changed.into_iter().collect();
            prop_assume!(!SEED_ENVIRONMENTS.contains(&changed.as_str()));
            prop_assert!(check_environment(&changed).is_err(), "{changed}");
        }
    }
}
