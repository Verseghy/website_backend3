//! The dashboard's rules, „Irányítópult” (ADR 0019 §6; parity NEW-12,
//! NAV-02): which sections it has and who sees each, which months its post
//! statistics count, and how long its figures are cached.
//!
//! The dashboard is one answer with one optional part per section
//! ([`Section`]). A section goes only to an account that meets what it asks
//! ([`Section::requires`]), so an account that meets none gets an answer
//! without parts, never a refusal: every signed-in account starts there. A
//! later section (ADR 0019 §6's table has six) is one more variant here, one
//! more read in `crate::models::dashboard` and one more optional member of the
//! answer.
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
//! **The cache** (ADR 0016 §2, ADR 0019 §6). A section's figures are the same
//! for every account that may see them, so the process keeps one copy of each
//! for [`CACHE_TTL`], under a key that names what it holds. The rankings and
//! the list of drafts are cut to [`RANKING_ROWS`] and [`WAITING_DRAFT_ROWS`]
//! rows, and the media storage's folders to
//! [`FOLDER_ROWS`](super::media_storage::FOLDER_ROWS), which keeps each value
//! far below the 64 KiB that ADR 0016 §2 allows.
//!
//! **The media storage** is measured by a daily job and not by the request
//! that shows it, so what it says is `super::media_storage`'s; here stands only
//! who sees it.

use std::{collections::BTreeMap, time::Duration};

use chrono::{DateTime, Datelike, Months, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::{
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
    /// Published posts per month, per author and per label.
    PostStatistics,
    /// The drafts that wait for a publisher.
    WaitingDrafts,
    /// What each folder of the uploads volume holds.
    MediaStorage,
}

impl Section {
    /// Every section, in the order of the page.
    pub const ALL: [Self; 3] = [
        Self::WaitingDrafts,
        Self::PostStatistics,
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
    #[must_use]
    pub const fn requires(self) -> &'static [Requirement] {
        match self {
            Self::PostStatistics => &[Requirement::Permission(Permission::EditPosts)],
            Self::WaitingDrafts => &[
                Requirement::Permission(Permission::EditPosts),
                Requirement::Permission(Permission::PublishPosts),
            ],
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
        authors,
        authz::{AccessAction, RESOURCE_ACCESS, Role, allows},
        labels,
        media_storage::{FOLDER_ROWS, MediaStorage, PlaceFigures, PlaceKind},
        posts,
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
        // supervisor and an admin publish posts too, a secretary does nothing
        // of the kind.
        for (role, expected) in [
            (
                Role::Writer,
                &[Section::PostStatistics, Section::MediaStorage][..],
            ),
            (Role::Secretary, &[]),
            (Role::Supervisor, &Section::ALL),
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
        assert_eq!(seen(&with_grants(&[edit])), [Section::PostStatistics]);
        assert_eq!(seen(&with_grants(&[publish])), []);
        assert_eq!(
            seen(&with_grants(&[edit, publish])),
            [Section::WaitingDrafts, Section::PostStatistics]
        );
    }

    #[test]
    fn the_media_storage_needs_the_permission_of_the_media_alone() {
        for permission in Permission::ALL {
            assert_eq!(
                seen(&with_grants(&[permission])).contains(&Section::MediaStorage),
                permission == Permission::ManageMedia,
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
        for json in [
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
