//! The dashboard's rules, „Irányítópult” (ADR 0019 §6; parity NEW-12,
//! NAV-02): which sections it has and who sees each, what each of them counts,
//! and how long its figures are cached. The periods of days are in [`days`].
//!
//! The dashboard is one answer with one optional part per section
//! ([`Section`]). A section goes only to an account that meets what it asks
//! ([`Section::requires`]), so an account that meets none gets an answer
//! without parts, never a refusal: every signed-in account starts there. The
//! sections are ADR 0019 §6's whole table, whose last row, the most-read posts
//! and pages, is two of them, because the two ask for different permissions. A
//! later one is one more variant here, one more read in
//! `crate::models::dashboard` and one more optional member of the answer.
//!
//! **Which posts the statistics count.** The posts that the public website
//! shows (`super::public_posts::VISIBLE`): published and not in the trash. A
//! draft is no news of the school yet, and has a section of its own; a post in
//! the trash is live nowhere (ADR 0011 §3).
//!
//! **Which months.** The current calendar month in Budapest and the
//! [`STATISTICS_MONTHS`]` - 1` before it, by the post's own date, not by when
//! it was written ([`StatisticsWindow`]). The authors and the labels are
//! ranked over the same months, so that the three figures of the section are
//! about the same posts. ADR 0019 §6's table names the three figures without a
//! period; the maintainer confirmed this one, "The last 12 months, as built"
//! (2026-12-22, research: DECISIONS R82 (D369)).
//!
//! **What an edit is.** [`counts_as_edit`] decides it for every action of the
//! activity log (ADR 0011 §5): what a person did to a record of the site's
//! content. Work on the accounts is no edit whatever the action
//! ([`ACCOUNTS`]), and an entry of the system or of the importer is no
//! person's. **What one request did is one edit**, whatever number of entries
//! it wrote: saving a week of the canteen writes up to five, moving forty posts
//! to the trash forty, and a save that also publishes the post two, and each is
//! one thing that a person did. The entries of a request carry its id, which
//! backend3 makes itself; an entry without one counts by itself.
//!
//! **The images of a record are the one exception.** The admin uploads a post's
//! index image and gallery, and the image of an author or a colleague, with one
//! request for each file, beside the request with the texts. By requests, one
//! save with thirty new pictures would be thirty-one edits. So an entry that
//! changed nothing but one of those columns
//! ([`FILE_OWNERS`](super::owned_files::FILE_OWNERS)) counts with what else the
//! same person did to the same record on the same Budapest day; when there was
//! nothing else, the images of that day are one edit, all together. The log
//! cannot tell the uploads of one save from a later save of images alone, so the
//! second save of a record on one day is not counted when it changes only
//! images.
//!
//! **Which records are read most.** Those that the public website shows now
//! (`super::public_posts::VISIBLE`, `super::public_pages::VISIBLE`). A counted
//! id may have lost its record since, or the record may be in the trash, a draft
//! or a hidden page: it is left out, and the next one takes its place, so that
//! the list never names what a reader could not open and never shows a hole
//! (public-api.md §15).
//!
//! **The cache** (ADR 0016 §2, ADR 0019 §6). A section's figures are the same
//! for every account that may see them, so the process keeps one copy of each
//! for [`CACHE_TTL`], under a key that names what it holds. Every
//! list is cut, to [`RANKING_ROWS`], [`WAITING_DRAFT_ROWS`],
//! [`EDITOR_ROWS`], [`MOST_READ_ROWS`] or
//! [`FOLDER_ROWS`](super::media_storage::FOLDER_ROWS) rows, which keeps each
//! value far below the 64 KiB that ADR 0016 §2 allows.
//!
//! **The media storage** is measured by a daily job and not by the request
//! that shows it, so what it says is `super::media_storage`'s; here stands only
//! who sees it.

pub mod days;

use std::{collections::BTreeMap, time::Duration};

use chrono::{DateTime, Datelike, Months, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::{
    activity::Action,
    authz::{AccountGrants, Permission, Requirement},
    budapest::{self, BudapestTimeError},
};

/// How many calendar months the post statistics cover, the current one
/// included: a year, so that a month stands beside every other month of the
/// school year.
pub const STATISTICS_MONTHS: u32 = 12;

/// How many authors, and how many labels, the statistics name: those with the
/// most posts. How many more there are is a number beside them
/// ([`Ranking::others`]).
pub const RANKING_ROWS: u64 = 10;

/// How many waiting drafts the dashboard names: the oldest ones. The post
/// list's „Piszkozat” filter shows all of them.
pub const WAITING_DRAFT_ROWS: u64 = 10;

/// How many people the edits per user name: those with the most edits. How
/// many more there are is a number beside them ([`EditsPerUser::others`]).
pub const EDITOR_ROWS: u64 = 10;

/// How many posts, and how many pages, the dashboard names for each period of
/// the most-read ones.
pub const MOST_READ_ROWS: u64 = 10;

/// The largest number of reads that the dashboard shows: 2^53 − 1, the largest
/// whole number that a reader of JSON in a browser keeps exactly. The reads of
/// a record are added up in SQL as `numeric`, which has no bound, and a larger
/// sum is shown as this one, so that no stored number can fail the page. With a
/// million reads a day it would take 24 million years to get there.
pub const LARGEST_READS: i64 = (1 << 53) - 1;

/// The type under which the activity log keeps the entries about an account
/// (ADR 0011 §4: the table's name).
///
/// None of them is an edit, also not one whose action would be
/// ([`counts_as_edit`]): creating an account or changing one's own name is work
/// on who may sign in, not on what the website shows. The media library's
/// entries need no such rule, because their actions are its own.
pub const ACCOUNTS: &str = "users";

/// How long the process keeps a section's figures: ADR 0019 §6's "a few
/// minutes". The dashboard may therefore show a draft that was published up to
/// this long ago; it says so on the page.
pub const CACHE_TTL: Duration = Duration::from_mins(3);

/// The cache key of the waiting drafts.
pub const WAITING_DRAFTS_KEY: &str = "dashboard:waiting_drafts";

/// The cache key of the media storage.
pub const MEDIA_STORAGE_KEY: &str = "dashboard:media_storage";

/// One section of the dashboard, a row of ADR 0019 §6's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// The drafts that wait for a publisher.
    WaitingDrafts,
    /// The next weekdays that have no canteen day yet.
    CanteenCoverage,
    /// Published posts per month, per author and per label.
    PostStatistics,
    /// The posts that the public API is asked for most.
    MostReadPosts,
    /// The information pages that the public API is asked for most.
    MostReadPages,
    /// How often each person changed the site's content.
    EditsPerUser,
    /// What each folder of the uploads volume holds.
    MediaStorage,
}

impl Section {
    /// Every section, in the order of the page: first the two that ask for
    /// something to be done, then what was published and what is read of it,
    /// then who did the work, and last the storage, which is about the server
    /// and changes once a day.
    pub const ALL: [Self; 7] = [
        Self::WaitingDrafts,
        Self::CanteenCoverage,
        Self::PostStatistics,
        Self::MostReadPosts,
        Self::MostReadPages,
        Self::EditsPerUser,
        Self::MediaStorage,
    ];

    /// What an account must meet to see the section, all of it.
    ///
    /// ADR 0019 §6 names a permission per section, and ADR 0007 §4 asks every
    /// dashboard figure for the list permission of the data it summarises. For
    /// the statistics the two are the same, `edit posts`. The waiting drafts
    /// ask for both: `publish posts`, and `edit posts`, without which no route
    /// shows the account a draft. An account that got `publish posts` alone as
    /// an extra grant would otherwise read the titles of drafts that it may not
    /// open. So the section asks what the access table's `publish` action on
    /// posts asks; the tests hold the two together.
    ///
    /// The media storage asks for `manage media`, which the media library's
    /// own list asks for, although it also counts the images of the posts and
    /// of the other records, which that library does not show: it names a
    /// folder and says how much it holds, and nothing of a record.
    ///
    /// The edits per user are the one section about people, so they ask for the
    /// `admin` role itself, as ADR 0019 §6 decides: `view logs`, which the
    /// activity log's own list asks for, may be granted to anybody, and no
    /// grant opens this section.
    #[must_use]
    pub const fn requires(self) -> &'static [Requirement] {
        match self {
            Self::PostStatistics | Self::MostReadPosts => {
                &[Requirement::Permission(Permission::EditPosts)]
            }
            Self::WaitingDrafts => &[
                Requirement::Permission(Permission::EditPosts),
                Requirement::Permission(Permission::PublishPosts),
            ],
            Self::CanteenCoverage => &[Requirement::Permission(Permission::EditCanteens)],
            Self::MostReadPages => &[Requirement::Permission(Permission::EditPages)],
            Self::EditsPerUser => &[Requirement::AdminRole],
            Self::MediaStorage => &[Requirement::Permission(Permission::ManageMedia)],
        }
    }

    /// Whether an account with `grants` sees the section.
    ///
    /// - `grants`: the account's roles and extra grants, as the route table's
    ///   guard read them for the request.
    #[must_use]
    pub fn is_shown_to(self, grants: &AccountGrants) -> bool {
        self.requires()
            .iter()
            .all(|requirement| requirement.is_met_by(grants))
    }
}

/// Whether an entry of the activity log with this action is an edit: a person
/// changed a record of the site's content (ADR 0011 §5). The caller leaves out
/// the entries about an account ([`ACCOUNTS`]).
///
/// - `action`: what the entry records.
///
/// The `match` names every action, so that a new one does not compile until
/// somebody has decided about it.
///
/// **An edit** is what changes a record: it was created, saved, saved from an
/// earlier version, put in the trash, taken out of it, deleted for good,
/// published or taken back, or put in another place of its list.
///
/// **No edit** is:
///
/// - a new preview link of a draft: it changes who can read the draft, and not
///   a word of it;
/// - the import, which no person did;
/// - everything about an account and its safety, such as signing in, signing
///   out, a failed sign-in, a lock, a new password: none of it is work on the
///   website, and a count of it would say when somebody was there;
/// - the work in the media library. An upload is one request for each file, so
///   the thirty pictures of one post would outweigh thirty posts that somebody
///   corrected; and a picture reaches the site through the save of the post
///   that shows it, which counts. What the files take has a section of its
///   own. The images that belong to a record itself are entries of that record
///   and not of the library: the module documentation says how they count.
#[must_use]
pub const fn counts_as_edit(action: Action) -> bool {
    match action {
        Action::Create
        | Action::Update
        | Action::Revert
        | Action::Delete
        | Action::Restore
        | Action::Purge
        | Action::Publish
        | Action::Unpublish
        | Action::Reorder => true,
        Action::PreviewLinkRegenerated
        | Action::Import
        | Action::Login
        | Action::LoginFailed
        | Action::Logout
        | Action::PasswordChanged
        | Action::ResetLinkIssued
        | Action::TemporaryPasswordIssued
        | Action::TotpEnabled
        | Action::TotpDisabled
        | Action::TotpReset
        | Action::RecoveryCodeUsed
        | Action::RecoveryCodesRegenerated
        | Action::AccountLocked
        | Action::AccountUnlocked
        | Action::UserActivated
        | Action::UserDeactivated
        | Action::RolesChanged
        | Action::GrantsChanged
        | Action::MediaFolderCreate
        | Action::MediaUpload
        | Action::MediaRename
        | Action::MediaMove
        | Action::MediaDelete
        | Action::MediaRestore
        | Action::MediaPurge => false,
    }
}

/// The stored names of the actions that are edits ([`counts_as_edit`]), in the
/// order of [`Action::ALL`]: what the query of the edits per user asks for.
#[must_use]
pub fn edit_action_names() -> Vec<&'static str> {
    Action::ALL
        .iter()
        .filter(|action| counts_as_edit(**action))
        .map(|action| action.as_str())
        .collect()
}

/// How many posts one calendar month has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthCount {
    /// The month, as its first day.
    pub month: NaiveDate,
    /// The posts whose date is in it.
    pub posts: i64,
}

/// How many posts one author, or one label, has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedCount {
    /// The record's id.
    pub id: i64,
    /// The record's name.
    pub name: String,
    /// Its posts.
    pub posts: i64,
}

/// The authors, or the labels, with the most posts.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Ranking {
    /// At most [`RANKING_ROWS`] of them, the one with the most posts first.
    pub rows: Vec<NamedCount>,
    /// How many more have at least one post.
    pub others: i64,
}

/// The post statistics of one [`StatisticsWindow`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostStatistics {
    /// Every month of the window, the latest first, those without a post
    /// included.
    pub months: Vec<MonthCount>,
    /// The authors of the window's posts.
    pub authors: Ranking,
    /// The live labels on the window's posts. A post with several counts for
    /// each of them, and one without a label for none.
    pub labels: Ranking,
}

/// A draft that waits for a publisher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingDraft {
    /// The post's id.
    pub id: i64,
    /// Its title.
    pub title: String,
    /// The name of its author, or `None` for a draft without one.
    pub author_name: Option<String>,
    /// When the draft was created: what "oldest" goes by, because a draft's
    /// date is the editor's to choose and may be missing.
    pub created_at: DateTime<Utc>,
}

/// The drafts that wait for a publisher.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WaitingDrafts {
    /// How many live drafts there are.
    pub total: i64,
    /// At most [`WAITING_DRAFT_ROWS`] of them, the oldest first.
    pub oldest: Vec<WaitingDraft>,
}

/// How often one person changed the site's content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserEdits {
    /// The account's id.
    pub id: i64,
    /// Its name, as the activity log shows it: also of an account that is
    /// deactivated or in the trash, and „Törölt felhasználó #<id>” of one that
    /// was anonymised (ADR 0006 §7).
    pub name: String,
    /// Whether the account is still in use: active and not in the trash.
    pub active: bool,
    /// Its edits in the last [`EDIT_DAYS_LONG`](days::EDIT_DAYS_LONG) days,
    /// at least one.
    pub long: i64,
    /// Those of them in the last [`EDIT_DAYS_SHORT`](days::EDIT_DAYS_SHORT)
    /// days.
    pub short: i64,
}

/// The people who changed the site's content.
///
/// The longer period decides who is named and in which order. In August and
/// September the last 30 days hold almost nobody, while the last 90 still say
/// who keeps the site; and a person who worked in the last 30 days worked in
/// the last 90 too, so nobody is missing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EditsPerUser {
    /// At most [`EDITOR_ROWS`] of them, the one with the most edits in the
    /// longer period first.
    pub rows: Vec<UserEdits>,
    /// How many more have at least one edit in the longer period.
    pub others: i64,
}

/// The weekdays of the next days that have no canteen day
/// ([`CoverageDays::without`](days::CoverageDays::without)).
///
/// A canteen day covers its date whatever its dishes are. Every save asks for
/// two or three, so only a day of the old site can hold fewer, and such a day
/// is there all the same (research: DECISIONS R73 (D343), R78 (D359)). A day in
/// the trash is not there (ADR 0011 §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanteenCoverage {
    /// The first day looked at, today.
    pub first: NaiveDate,
    /// The last day looked at.
    pub last: NaiveDate,
    /// The weeks with a missing weekday, the nearest first; empty when every
    /// weekday has a canteen day.
    pub weeks: Vec<UncoveredWeek>,
}

/// The weekdays of one ISO week that have no canteen day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncoveredWeek {
    /// The ISO week-numbering year.
    pub iso_year: i32,
    /// The week's number in it, 1 to 53.
    pub iso_week: u32,
    /// The days, in order; never empty.
    pub days: Vec<NaiveDate>,
}

/// How often the public API was asked for one post, or one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordReads {
    /// The record's id.
    pub id: i64,
    /// Its title.
    pub title: String,
    /// Its reads, at least one and at most [`LARGEST_READS`].
    pub reads: i64,
}

/// The posts, or the pages, that the public API is asked for most.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MostRead {
    /// At most [`MOST_READ_ROWS`] of the last
    /// [`READ_DAYS_SHORT`](days::READ_DAYS_SHORT) days, the most read first.
    pub short: Vec<RecordReads>,
    /// The same of the last [`READ_DAYS_LONG`](days::READ_DAYS_LONG) days.
    pub long: Vec<RecordReads>,
}

/// The months that the post statistics count, and the instants that bound
/// them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatisticsWindow {
    /// The first days of the months, the latest first; never empty.
    months: Vec<NaiveDate>,
    /// The Budapest midnight at which the earliest month begins.
    from: DateTime<Utc>,
    /// The Budapest midnight at which the month after the latest begins.
    until: DateTime<Utc>,
}

impl StatisticsWindow {
    /// The window at `now`: the calendar month that contains it in Budapest
    /// (ADR 0010 point 7) and the [`STATISTICS_MONTHS`]` - 1` before it.
    ///
    /// - `now`: the current instant from the caller's injected clock.
    ///
    /// # Errors
    ///
    /// The errors of [`budapest::today`] and [`budapest::date_to_midnight`]:
    /// a month that begins without a midnight (before 1984 only), or an
    /// instant at an end of chrono's range.
    pub fn at(now: DateTime<Utc>) -> Result<Self, BudapestTimeError> {
        let today = budapest::today(now)?;
        let out_of_range = || BudapestTimeError::OutOfRange {
            value: now.naive_utc(),
        };
        let latest = today.with_day(1).ok_or_else(out_of_range)?;
        let months: Vec<NaiveDate> = (0..STATISTICS_MONTHS)
            .map(|back| latest.checked_sub_months(Months::new(back)))
            .collect::<Option<_>>()
            .ok_or_else(out_of_range)?;
        let earliest = months.last().copied().unwrap_or(latest);
        let next = latest
            .checked_add_months(Months::new(1))
            .ok_or_else(out_of_range)?;
        Ok(Self {
            months,
            from: budapest::date_to_midnight(earliest)?,
            until: budapest::date_to_midnight(next)?,
        })
    }

    /// The first days of the months, the latest first.
    #[must_use]
    pub fn months(&self) -> &[NaiveDate] {
        &self.months
    }

    /// The first instant of the window: a post counts from it on.
    #[must_use]
    pub const fn from(&self) -> DateTime<Utc> {
        self.from
    }

    /// The first instant after the window: a post counts before it.
    #[must_use]
    pub const fn until(&self) -> DateTime<Utc> {
        self.until
    }

    /// The counts of every month of the window, the latest first.
    ///
    /// - `counted`: the posts by the first day of their month, as the database
    ///   groups them: only the months that have a post, in any order.
    ///
    /// A month that `counted` lacks has none. A month outside the window is
    /// left out; a query bounded by [`Self::from`] and [`Self::until`]
    /// returns none.
    #[must_use]
    pub fn fill(&self, counted: &[(NaiveDate, i64)]) -> Vec<MonthCount> {
        let by_month: BTreeMap<NaiveDate, i64> = counted.iter().copied().collect();
        self.months
            .iter()
            .map(|month| MonthCount {
                month: *month,
                posts: by_month.get(month).copied().unwrap_or(0),
            })
            .collect()
    }

    /// The cache key of this window's post statistics. It names the current
    /// month, so that figures cached just before the first of a month are not
    /// shown for the next one.
    #[must_use]
    pub fn cache_key(&self) -> String {
        let latest = self.months.first().copied().unwrap_or_default();
        format!("dashboard:post_statistics:{latest}")
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone as _};
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        activity::{ActionGroup, PEOPLE_ENTITY_TYPES},
        authors,
        authz::{AccessAction, RESOURCE_ACCESS, Role, allows},
        labels,
        media_storage::{FOLDER_ROWS, MediaStorage, PlaceFigures, PlaceKind},
        pages, posts, users,
    };

    /// An instant of UTC, `YYYY-MM-DD HH:MM`.
    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, 0)
            .single()
            .expect("an instant")
    }

    /// The first day of a month.
    fn first(year: i32, month: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, 1).expect("a month")
    }

    /// An account with one role and no extra grant.
    fn with_role(role: Role) -> AccountGrants {
        AccountGrants {
            roles: [role].into(),
            ..AccountGrants::default()
        }
    }

    /// An account with extra grants and no role.
    fn with_grants(permissions: &[Permission]) -> AccountGrants {
        AccountGrants {
            extra: permissions.iter().copied().collect(),
            ..AccountGrants::default()
        }
    }

    /// The sections that an account sees.
    fn seen(grants: &AccountGrants) -> Vec<Section> {
        Section::ALL
            .into_iter()
            .filter(|section| section.is_shown_to(grants))
            .collect()
    }

    #[test]
    fn each_role_sees_the_sections_of_its_permissions() {
        // ADR 0007 §2: a writer edits posts and manages the media, a
        // supervisor publishes posts too, a secretary has the canteen, and an
        // admin has everything, the pages and the people's edits included.
        for (role, expected) in [
            (
                Role::Writer,
                &[
                    Section::PostStatistics,
                    Section::MostReadPosts,
                    Section::MediaStorage,
                ][..],
            ),
            (Role::Secretary, &[Section::CanteenCoverage]),
            (
                Role::Supervisor,
                &[
                    Section::WaitingDrafts,
                    Section::PostStatistics,
                    Section::MostReadPosts,
                    Section::MediaStorage,
                ],
            ),
            (Role::Admin, &Section::ALL),
        ] {
            assert_eq!(seen(&with_role(role)), expected, "{role:?}");
        }
        assert_eq!(seen(&AccountGrants::default()), []);
    }

    #[test]
    fn the_waiting_drafts_need_both_permissions_of_the_posts() {
        let edit = Permission::EditPosts;
        let publish = Permission::PublishPosts;
        assert_eq!(
            seen(&with_grants(&[edit])),
            [Section::PostStatistics, Section::MostReadPosts]
        );
        assert_eq!(seen(&with_grants(&[publish])), []);
        assert_eq!(
            seen(&with_grants(&[edit, publish])),
            [
                Section::WaitingDrafts,
                Section::PostStatistics,
                Section::MostReadPosts,
            ]
        );
    }

    #[test]
    fn a_section_of_one_permission_needs_that_one_alone() {
        for permission in Permission::ALL {
            for (section, needed) in [
                (Section::CanteenCoverage, Permission::EditCanteens),
                (Section::PostStatistics, Permission::EditPosts),
                (Section::MostReadPosts, Permission::EditPosts),
                (Section::MostReadPages, Permission::EditPages),
                (Section::MediaStorage, Permission::ManageMedia),
            ] {
                assert_eq!(
                    seen(&with_grants(&[permission])).contains(&section),
                    permission == needed,
                    "{section:?} {permission:?}"
                );
            }
        }
    }

    #[test]
    fn only_the_admin_role_shows_the_edits_of_the_people() {
        // ADR 0019 §6: per-person data. No grant opens it, not even all of
        // them together, and no other role does with all of them.
        for role in Role::ALL {
            let mut grants = with_grants(&Permission::ALL);
            assert!(!Section::EditsPerUser.is_shown_to(&grants));
            grants.roles = [role].into();
            assert_eq!(
                Section::EditsPerUser.is_shown_to(&grants),
                role == Role::Admin,
                "{role:?}"
            );
        }
        for permission in Permission::ALL {
            assert!(
                !Section::EditsPerUser.is_shown_to(&with_grants(&[permission])),
                "{permission:?}"
            );
        }
    }

    #[test]
    fn a_section_asks_what_the_access_table_asks() {
        // ADR 0007 §4: the list permission of the data, and for the drafts
        // that wait for a publisher what the `publish` action asks.
        let every_pair = Permission::ALL.into_iter().flat_map(|one| {
            Permission::ALL
                .into_iter()
                .map(move |other| with_grants(&[one, other]))
        });
        for grants in every_pair.chain(Role::ALL.map(with_role)) {
            for (section, resource, action) in [
                (Section::PostStatistics, "posts", AccessAction::List),
                (Section::WaitingDrafts, "posts", AccessAction::Publish),
                (Section::CanteenCoverage, "canteen_days", AccessAction::List),
                (Section::MostReadPosts, "posts", AccessAction::List),
                (Section::MostReadPages, "pages", AccessAction::List),
                (Section::MediaStorage, "media", AccessAction::List),
            ] {
                assert_eq!(
                    section.is_shown_to(&grants),
                    allows(RESOURCE_ACCESS, resource, action, &grants),
                    "{section:?} {grants:?}"
                );
            }
        }
    }

    #[test]
    fn the_edits_of_the_people_are_a_part_of_what_the_activity_log_shows() {
        // ADR 0007 §4: whoever sees the figure may also list its data.
        for grants in Role::ALL.map(with_role) {
            if Section::EditsPerUser.is_shown_to(&grants) {
                assert!(allows(
                    RESOURCE_ACCESS,
                    "activity",
                    AccessAction::List,
                    &grants
                ));
            }
        }
    }

    #[test]
    fn an_edit_is_a_change_of_the_sites_content() {
        // Each action of ADR 0011 §5 with what this module decided about it.
        let expected = |name: &str| match name {
            "create" | "update" | "revert" | "delete" | "restore" | "purge" | "publish"
            | "unpublish" | "reorder" => true,
            "preview_link_regenerated"
            | "import"
            | "login"
            | "login_failed"
            | "logout"
            | "password_changed"
            | "reset_link_issued"
            | "temporary_password_issued"
            | "totp_enabled"
            | "totp_disabled"
            | "totp_reset"
            | "recovery_code_used"
            | "recovery_codes_regenerated"
            | "account_locked"
            | "account_unlocked"
            | "user_activated"
            | "user_deactivated"
            | "roles_changed"
            | "grants_changed"
            | "media_folder_create"
            | "media_upload"
            | "media_rename"
            | "media_move"
            | "media_delete"
            | "media_restore"
            | "media_purge" => false,
            other => panic!("decide whether {other} is an edit (counts_as_edit)"),
        };
        for action in Action::ALL.iter().copied() {
            assert_eq!(
                counts_as_edit(action),
                expected(action.as_str()),
                "{action}"
            );
            // Nothing about an account and nothing of the media library.
            if action.group() != ActionGroup::Content {
                assert!(!counts_as_edit(action), "{action}");
            }
        }
    }

    #[test]
    fn the_query_asks_for_the_names_of_the_edits() {
        assert_eq!(
            edit_action_names(),
            [
                "create",
                "update",
                "revert",
                "delete",
                "restore",
                "purge",
                "publish",
                "unpublish",
                "reorder",
            ]
        );
    }

    #[test]
    fn the_accounts_are_a_type_of_the_activity_log() {
        assert!(PEOPLE_ENTITY_TYPES.contains(&ACCOUNTS));
    }

    #[test]
    fn the_window_is_the_current_month_and_the_eleven_before_it() {
        let window = StatisticsWindow::at(utc(2026, 12, 22, 9, 0)).expect("a window");
        assert_eq!(window.months().len(), 12);
        assert_eq!(window.months().first(), Some(&first(2026, 12)));
        assert_eq!(window.months().last(), Some(&first(2026, 1)));
        // Budapest's winter midnights, 23:00 UTC of the day before.
        assert_eq!(window.from(), utc(2025, 12, 31, 23, 0));
        assert_eq!(window.until(), utc(2026, 12, 31, 23, 0));
        assert_eq!(window.cache_key(), "dashboard:post_statistics:2026-12-01");
    }

    #[test]
    fn the_month_turns_at_midnight_in_budapest() {
        // 2026-09-01 begins in Budapest at 22:00 UTC of 31 August, in summer
        // time.
        for (now, month) in [
            (utc(2026, 8, 31, 21, 59), first(2026, 8)),
            (utc(2026, 8, 31, 22, 0), first(2026, 9)),
        ] {
            let window = StatisticsWindow::at(now).expect("a window");
            assert_eq!(window.months().first(), Some(&month), "{now}");
        }
        let window = StatisticsWindow::at(utc(2026, 8, 31, 22, 0)).expect("a window");
        assert_eq!(window.from(), utc(2025, 9, 30, 22, 0));
        assert_eq!(window.until(), utc(2026, 9, 30, 22, 0));
    }

    #[test]
    fn an_instant_at_the_end_of_the_range_is_an_error() {
        for now in [DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC] {
            assert!(StatisticsWindow::at(now).is_err(), "{now}");
        }
    }

    #[test]
    fn a_month_without_a_post_counts_none() {
        let window = StatisticsWindow::at(utc(2026, 12, 22, 9, 0)).expect("a window");
        let counted = [
            (first(2026, 1), 4),
            (first(2026, 12), 7),
            // Not of the window.
            (first(2025, 12), 9),
        ];
        let months = window.fill(&counted);
        let posts: Vec<i64> = months.iter().map(|month| month.posts).collect();
        assert_eq!(posts, [7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4]);
        let days: Vec<NaiveDate> = months.iter().map(|month| month.month).collect();
        assert_eq!(days, window.months());
    }

    #[test]
    fn the_largest_cached_values_stay_well_below_the_limit() {
        // ADR 0016 §2: well below 64 KiB, even when every name and title has
        // its most characters and each is one that JSON writes with six bytes
        // (`\u0001`), the longest form of one.
        let ranking = |max_chars: usize| Ranking {
            rows: (0..RANKING_ROWS)
                .map(|_| NamedCount {
                    id: i64::MAX,
                    name: "\u{1}".repeat(max_chars),
                    posts: i64::MAX,
                })
                .collect(),
            others: i64::MAX,
        };
        let statistics = PostStatistics {
            months: StatisticsWindow::at(utc(2026, 12, 22, 9, 0))
                .expect("a window")
                .fill(&[]),
            authors: ranking(authors::NAME_MAX_CHARS),
            labels: ranking(labels::NAME_MAX_CHARS),
        };
        let drafts = WaitingDrafts {
            total: i64::MAX,
            oldest: (0..WAITING_DRAFT_ROWS)
                .map(|_| WaitingDraft {
                    id: i64::MAX,
                    title: "\u{1}".repeat(posts::TITLE_MAX_CHARS),
                    author_name: Some("\u{1}".repeat(authors::NAME_MAX_CHARS)),
                    created_at: utc(2026, 12, 22, 9, 0),
                })
                .collect(),
        };
        // A name on the volume has 255 bytes at most, and 765 once each of
        // them is no text and becomes U+FFFD; control characters are longer in
        // JSON than that.
        let now = utc(2026, 12, 22, 9, 0);
        let storage = MediaStorage::new(
            Some(now),
            Some(now + TimeDelta::days(1)),
            (0..3 * FOLDER_ROWS)
                .map(|_| PlaceFigures {
                    kind: PlaceKind::Folder,
                    name: "\u{1}".repeat(255),
                    bytes: i64::MAX,
                    files: i64::MAX,
                })
                .collect(),
        );
        let edits = EditsPerUser {
            rows: (0..EDITOR_ROWS)
                .map(|_| UserEdits {
                    id: i64::MAX,
                    name: "\u{1}".repeat(users::NAME_MAX_CHARS),
                    active: false,
                    long: i64::MAX,
                    short: i64::MAX,
                })
                .collect(),
            others: i64::MAX,
        };
        let most_read = |max_chars: usize| {
            let rows: Vec<RecordReads> = (0..MOST_READ_ROWS)
                .map(|_| RecordReads {
                    id: i64::MAX,
                    title: "\u{1}".repeat(max_chars),
                    reads: LARGEST_READS,
                })
                .collect();
            MostRead {
                short: rows.clone(),
                long: rows,
            }
        };
        let coverage = days::CoverageDays::at(now).expect("the days").without(&[]);
        for json in [
            serde_json::to_string(&edits).expect("the edits"),
            serde_json::to_string(&most_read(posts::TITLE_MAX_CHARS)).expect("the posts"),
            serde_json::to_string(&most_read(pages::TITLE_MAX_CHARS)).expect("the pages"),
            serde_json::to_string(&coverage).expect("the coverage"),
            serde_json::to_string(&statistics).expect("the statistics"),
            serde_json::to_string(&drafts).expect("the drafts"),
            serde_json::to_string(&storage).expect("the media storage"),
        ] {
            assert!(json.len() < 34 * 1024, "{} bytes", json.len());
        }
    }

    proptest! {
        #[test]
        fn every_instant_of_the_window_is_of_one_of_its_months(
            // 1990 to 2099, whose months all begin with a midnight.
            seconds in 631_152_000_i64..4_102_000_000,
            days in 0_i64..366,
        ) {
            let now = Utc.timestamp_opt(seconds, 0).single().expect("an instant");
            let window = StatisticsWindow::at(now).expect("a window");
            prop_assert!(window.from() <= now && now < window.until());
            prop_assert_eq!(window.months().len(), STATISTICS_MONTHS as usize);
            // Each month is the one before the month that precedes it.
            for pair in window.months().windows(2) {
                prop_assert_eq!(pair[0].checked_sub_months(Months::new(1)), Some(pair[1]));
            }
            // A day of the window falls in exactly one of the months.
            let length = (window.until() - window.from()).num_days();
            let day = budapest::today(window.from() + TimeDelta::days(days % length))
                .expect("a day");
            let month = day.with_day(1).expect("a month");
            prop_assert_eq!(window.months().iter().filter(|one| **one == month).count(), 1);
        }

        #[test]
        fn filling_keeps_every_count_of_the_window(
            counts in proptest::collection::btree_map(0_usize..12, 1_i64..1000, 0..12),
        ) {
            let window = StatisticsWindow::at(utc(2026, 12, 22, 9, 0)).expect("a window");
            let counted: Vec<(NaiveDate, i64)> = counts
                .iter()
                .map(|(index, posts)| (window.months()[*index], *posts))
                .collect();
            let filled = window.fill(&counted);
            prop_assert_eq!(filled.len(), 12);
            for (index, month) in filled.iter().enumerate() {
                prop_assert_eq!(month.month, window.months()[index]);
                prop_assert_eq!(month.posts, counts.get(&index).copied().unwrap_or(0));
            }
        }
    }
}
