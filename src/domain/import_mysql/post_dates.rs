//! D1 and D5, the two defects of a legacy post's date (docs/design/
//! data-migration.md §8.1), as rules of the generic defect detector
//! ([`super::defects`], ADR 0017 §3, ADR 0047), and the day that the posts
//! step writes once the detector has decided them (§5.2, §6.1).
//!
//! - **D1, dates one day early** ([`EarlyDates`], parity POS-H15). The post
//!   date was once a `TIMESTAMP` that held the local midnight, and backend2's
//!   fix 11 cast it to `DATE` without the zone correction, so a post written
//!   before then shows its date one day early. A post is an instance when it
//!   was created before [`EARLY_DATES_BEFORE`] and has a real date: neither
//!   NULL nor the 1970 sentinel, which is D5's. The precondition of its
//!   `[[post_date_shift]]` entry is the source date (`expect_date`); the
//!   entry's resolution, and the default that a dry run proposes without
//!   one, is the day after it.
//! - **D5, the 1970 sentinel** ([`SentinelDates`], parity POS-H14).
//!   backend2's fix 13 wrote `1970-01-01` ([`SENTINEL_DATE`]) into the
//!   drafts that had no date. Every post dated with the sentinel is an
//!   instance, a draft or a published post (the maintainer's answer of
//!   2026-12-10, research: DECISIONS R53 (D233)): no post is imported with
//!   the placeholder without a decision. The precondition of its
//!   `[[post_sentinel_date]]` entry is the sentinel on a post in the state
//!   the editors signed it in ([`Value::PostDate`]), so an entry signed for
//!   a draft no longer holds once its post is published, and the other way
//!   round. The two states are resolved differently
//!   ([`SentinelResolution`]):
//!   - a **draft** gets no date at all, the resolution of its entry and the
//!     default that a dry run proposes without one;
//!   - a **published post** keeps a date: ADR 0018 §1.3 requires one on
//!     every published post, and the table's `CHECK (NOT published OR date
//!     IS NOT NULL)` refuses a row without one. So its entry gives the date
//!     it gets (`set_date`), which the editors choose, and the rule
//!     proposes no default: a dry run lists the post, keeps its source date
//!     in the rolled-back rows and fails at its end, and `apply` stops at
//!     it. Nothing chooses a published post's date silently.
//!
//! Both defects need an entry for every instance
//! ([`super::defects::EntryPolicy::Required`]): without one, a dry run
//! applies the default where the rule has one, lists the post and fails at
//! its end, while `apply` stops at the first. A draft whose date is NULL in
//! the source is no instance of either: it is imported without a date, like
//! the drafts that D5 resolves, and all of them are listed with the
//! exemption `date_required` (§4.3). The admin asks for a date at the next
//! save of each, prefilled with today's (ADR 0018 §1.3).
//!
//! **Decided before the row is written.** `revisions` is append-only (ADR
//! 0011 §5), and the shared writer appends each post's `import` revision as
//! it writes `posts`. So the posts step runs both rules first and hands
//! their decisions, as [`PostDates`], to `LegacyPost::import`, which gives
//! the row, its revision snapshot and V4's expected cells the same day.
//!
//! **On the sign-off sheet.** An instance names its post. A published post
//! also names the page that shows it on the live site, `/posts/<id>`; a
//! draft names none, because the live site shows a draft only through its
//! preview link, whose token is a credential and never goes on the sheet
//! (public-api.md §7.3). The sheet shows each post's date in the current
//! database beside the proposed one, the value that the entry's
//! `expect_date` records (`super::signoff`). A published D5 post without an
//! entry proposes nothing, which the sheet says, so the editors give its
//! date.
//!
//! The rules read only a post's id, its creation instant, its day and
//! whether it is published ([`PostDay`]), never a title or another value
//! that could reach the report.

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use chrono::{DateTime, Days, NaiveDate, Utc};

use super::{
    defects::{Decisions, DefectId, DefectRule, Instance, Proposal, PublicPath, Subject, Value},
    posts::LegacyPost,
    resolutions::{PostDateShift, PostSentinelDate, SENTINEL_DATE},
    tables::ResolvedIds,
};

/// D1's cut-off: a post created before this instant, `2022-01-21T00:00:00Z`,
/// holds the date that backend2's cast left one day early
/// (data-migration.md §8.1: `created_at < '2022-01-21'`). The legacy
/// `created_at` is a `DATETIME` that Laravel wrote in UTC (§5.2), so the
/// comparison is between UTC instants.
pub const EARLY_DATES_BEFORE: DateTime<Utc> = NaiveDate::from_ymd_opt(2022, 1, 21)
    .expect("2022-01-21 is a calendar date")
    .and_hms_opt(0, 0, 0)
    .expect("midnight is a time of day")
    .and_utc();

/// What D1 and D5 read of a legacy post: nothing but the four values their
/// rules need, so no title or other content can reach an instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostDay {
    /// The post's id (`posts_data.id`).
    pub id: NonZeroU32,
    /// When the post was created, the legacy `created_at` read as UTC.
    pub created_at: DateTime<Utc>,
    /// The post's calendar day as stored, `None` for NULL.
    pub date: Option<NaiveDate>,
    /// Whether the post is published.
    pub published: bool,
}

impl From<&LegacyPost> for PostDay {
    /// The values of `post` that D1 and D5 read.
    fn from(post: &LegacyPost) -> Self {
        Self {
            id: post.id,
            created_at: post.created_at,
            date: post.date,
            published: post.published,
        }
    }
}

impl PostDay {
    /// The day that D1 finds one day early: the post's date, when the post
    /// was created before [`EARLY_DATES_BEFORE`] and the date is neither
    /// NULL nor the sentinel; otherwise `None`.
    #[must_use]
    pub fn early_day(&self) -> Option<NaiveDate> {
        self.date
            .filter(|day| self.created_at < EARLY_DATES_BEFORE && *day != SENTINEL_DATE)
    }

    /// Whether D5 finds the post: it is dated with the sentinel, whether it
    /// is a draft or published (research: DECISIONS R53 (D233)).
    #[must_use]
    pub fn has_sentinel(&self) -> bool {
        self.date == Some(SENTINEL_DATE)
    }

    /// Where the editors can see the post on the live site: `/posts/<id>`
    /// for a published post, nothing for a draft, which the live site shows
    /// only through its preview link (the module documentation).
    #[must_use]
    pub fn paths(&self) -> Vec<PublicPath> {
        if self.published {
            vec![PublicPath::Post(self.id)]
        } else {
            Vec::new()
        }
    }

    /// The post's date as D1's precondition compares it: the day, or
    /// [`Value::Null`] for none.
    fn found(&self) -> Value {
        self.date.map_or(Value::Null, Value::Date)
    }

    /// The post's date as D5's precondition compares it: the day, or none,
    /// on a draft or a published post ([`Value::PostDate`]).
    fn found_in_state(&self) -> Value {
        Value::PostDate {
            date: self.date,
            published: self.published,
        }
    }
}

/// The day after `day`, which D1 gives a post.
///
/// - `day`: the post's day as the source holds it.
///
/// chrono's last day, in the year 262142, has none and stands for itself.
/// No source date comes near it: MySQL's `DATE` and TOML's dates end on
/// 9999-12-31, and a day after 2099 is refused anyway when the post is
/// stored (`input::stored_day`, ADR 0041 §2).
#[must_use]
pub fn day_after(day: NaiveDate) -> NaiveDate {
    day.succ_opt().unwrap_or(day)
}

/// D1's resolution of `day`, as the report and the sign-off sheet show it:
/// the day after it.
fn shifted(day: NaiveDate) -> Proposal<NaiveDate> {
    let next = day_after(day);
    Proposal {
        resolution: next,
        shown: Value::Date(next),
    }
}

/// D5's resolution of a post dated with the sentinel (the module
/// documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentinelResolution {
    /// A draft is imported without a date (`posts.date` is NULL), which the
    /// report shows as `none` and the sign-off sheet as „dátum nélkül”
    /// (`super::signoff`): a draft's entry's resolution and the default.
    NoDate,
    /// A published post is imported with the date that its entry gives
    /// (`set_date`), which the report and the sheet show as that day. No
    /// default gives one.
    Date(NaiveDate),
}

impl SentinelResolution {
    /// The resolution as the report and the sign-off sheet show it.
    const fn proposal(self) -> Proposal<Self> {
        Proposal {
            resolution: self,
            shown: match self {
                Self::NoDate => Value::Null,
                Self::Date(date) => Value::Date(date),
            },
        }
    }

    /// The day that the resolution writes: none, or the entry's date.
    #[must_use]
    pub const fn day(self) -> Option<NaiveDate> {
        match self {
            Self::NoDate => None,
            Self::Date(date) => Some(date),
        }
    }
}

/// The D1 date of the post that `subject` names in `rows`, in the form of an
/// entry's `expect_date`, or `None` when no row is that post.
fn found_date(rows: &[PostDay], subject: &Subject) -> Option<Value> {
    find(rows, subject).map(PostDay::found)
}

/// The row of the post that `subject` names, if any.
fn find<'a>(rows: &'a [PostDay], subject: &Subject) -> Option<&'a PostDay> {
    let Subject::Post(id) = subject else {
        return None;
    };
    rows.iter().find(|row| row.id == *id)
}

/// The D1 rule (data-migration.md §8.1, parity POS-H15): a post created
/// before [`EARLY_DATES_BEFORE`] with a real date shows it one day early.
/// Its instance's precondition is the source date, and its default the day
/// after it, as an entry's resolution is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EarlyDates;

impl DefectRule for EarlyDates {
    type Row = PostDay;
    type Entry = PostDateShift;
    type Resolution = NaiveDate;
    const DEFECT: DefectId = DefectId::D1;

    /// Every post with an [`PostDay::early_day`], with its public page if
    /// it is published, and the day after as the proposed default.
    fn detect(&self, rows: &[PostDay]) -> Vec<Instance<NaiveDate>> {
        rows.iter()
            .filter_map(|row| {
                let day = row.early_day()?;
                Some(
                    Instance::new(Subject::Post(row.id), Value::Date(day))
                        .with_paths(row.paths())
                        .with_proposed(shifted(day)),
                )
            })
            .collect()
    }

    /// The post's date, whatever it is now (a NULL, the sentinel, or the
    /// date of a post created after the cut-off), or `None` when the post
    /// is gone.
    fn found(&self, rows: &[PostDay], subject: &Subject) -> Option<Value> {
        found_date(rows, subject)
    }

    /// The day after the signed `expect_date`, which equals the source date
    /// once the precondition holds.
    fn resolution(&self, entry: &PostDateShift) -> Proposal<NaiveDate> {
        shifted(entry.expect_date)
    }
}

/// The D5 rule (data-migration.md §8.1, parity POS-H14): a post whose date
/// is the 1970 sentinel, a draft or a published one. Its instance's
/// precondition is the sentinel on a post in its current state; a draft's
/// default is no date, and a published post has no default (the module
/// documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SentinelDates;

impl DefectRule for SentinelDates {
    type Row = PostDay;
    type Entry = PostSentinelDate;
    type Resolution = SentinelResolution;
    const DEFECT: DefectId = DefectId::D5;

    /// Every post dated with the sentinel: a draft without a public page (a
    /// draft's is its preview link) and with no date as the proposed
    /// default; a published post with its page and no default, because
    /// only the editors can say which date it keeps.
    fn detect(&self, rows: &[PostDay]) -> Vec<Instance<SentinelResolution>> {
        rows.iter()
            .filter(|row| row.has_sentinel())
            .map(|row| {
                let instance = Instance::new(Subject::Post(row.id), row.found_in_state())
                    .with_paths(row.paths());
                if row.published {
                    instance
                } else {
                    instance.with_proposed(SentinelResolution::NoDate.proposal())
                }
            })
            .collect()
    }

    /// The post's date and state, whatever they are now (a real day, or a
    /// NULL, on a draft or a published post), or `None` when the post is
    /// gone.
    fn found(&self, rows: &[PostDay], subject: &Subject) -> Option<Value> {
        find(rows, subject).map(PostDay::found_in_state)
    }

    /// No date for a draft's entry, the entry's `set_date` for a published
    /// post's. Its precondition, the sentinel on a post in the state that
    /// the entry states, holds here, so the post is in that state.
    fn resolution(&self, entry: &PostSentinelDate) -> Proposal<SentinelResolution> {
        entry
            .set_date
            .map_or(SentinelResolution::NoDate, SentinelResolution::Date)
            .proposal()
    }
}

/// The days that a run of [`EarlyDates`] and [`SentinelDates`] decided, by
/// post: the posts step hands it to `LegacyPost::import`, which writes each
/// post with the day it says ([`Self::day_of`]).
///
/// The decisions are the detector's: an entry's resolution, the default
/// that a dry run applies to an instance without a valid entry, or nothing
/// where the source value is kept (a published D5 post without a valid
/// entry in a dry run). A post that neither rule found keeps its legacy
/// day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostDates {
    /// The posts that D1 moves, with their new day.
    shifted: BTreeMap<NonZeroU32, NaiveDate>,
    /// The posts whose sentinel D5 resolves, each with its resolution.
    sentinels: BTreeMap<NonZeroU32, SentinelResolution>,
}

impl PostDates {
    /// The days that the two runs decided.
    ///
    /// - `early`: what the detector decided for D1 ([`EarlyDates`]).
    /// - `sentinels`: what it decided for D5 ([`SentinelDates`]).
    #[must_use]
    pub fn new(early: &Decisions<NaiveDate>, sentinels: &Decisions<SentinelResolution>) -> Self {
        let post = |subject: &Subject| match subject {
            Subject::Post(id) => Some(*id),
            _ => None,
        };
        Self {
            shifted: early
                .iter()
                .filter_map(|(subject, decision)| Some((post(subject)?, *decision.resolution()?)))
                .collect(),
            sentinels: sentinels
                .iter()
                .filter_map(|(subject, decision)| Some((post(subject)?, *decision.resolution()?)))
                .collect(),
        }
    }

    /// The day that the import writes for the post `id`: D5's (none, or
    /// the entry's date), D1's new day, otherwise `legacy`.
    ///
    /// - `id`: the post.
    /// - `legacy`: its day as the source holds it.
    #[must_use]
    pub fn day_of(&self, id: NonZeroU32, legacy: Option<NaiveDate>) -> Option<NaiveDate> {
        if let Some(resolution) = self.sentinels.get(&id) {
            return resolution.day();
        }
        self.shifted.get(&id).copied().or(legacy)
    }

    /// The ids that each resolution changed, for the posts' `import`
    /// activity entry (data-migration.md §5.4): D1's and D5's, each only
    /// when it changed one.
    #[must_use]
    pub fn resolved(&self) -> ResolvedIds {
        let shifted: BTreeSet<i64> = self.shifted.keys().map(|id| id.get().into()).collect();
        let sentinels: BTreeSet<i64> = self.sentinels.keys().map(|id| id.get().into()).collect();
        [(DefectId::D1, shifted), (DefectId::D5, sentinels)]
            .into_iter()
            .filter(|(_, changed)| !changed.is_empty())
            .collect()
    }
}

/// The day that each post must show after D1 and D5, worked out for V11
/// (data-migration.md §10) from the legacy row and the signed entries alone.
///
/// V11 is there to find a mistake in the way from the source to the row, so
/// it takes nothing of that way: neither the detector's decisions nor
/// [`PostDates`], which the row, its revision and V4 are made with. The two
/// rules are written down here a second time, as data-migration.md §8.1
/// states them, and a test holds the two readings together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignedDates {
    /// What the signed D5 entries give, by post: a draft's entry no date, a
    /// published post's the date that the editors chose.
    sentinels: BTreeMap<NonZeroU32, Option<NaiveDate>>,
}

impl SignedDates {
    /// The dates that the resolution file signs.
    ///
    /// - `sentinels`: the file's D5 entries (`post_sentinel_date`). D1's
    ///   entries hold no date of their own: each signs that the day after the
    ///   source's date is right.
    #[must_use]
    pub fn new(sentinels: &[PostSentinelDate]) -> Self {
        Self {
            sentinels: sentinels
                .iter()
                .map(|entry| (entry.post_id, entry.set_date))
                .collect(),
        }
    }

    /// The calendar day that the import must store for `post`, or `None` for
    /// no date:
    ///
    /// - a post dated with the sentinel: the date of its entry for a
    ///   published post, none for a draft. An entry that was signed for the
    ///   other state does not hold, and a published post without a valid entry
    ///   keeps the sentinel, which only a dry run writes (and rolls back);
    /// - a post created before [`EARLY_DATES_BEFORE`] with another date: the
    ///   day after it;
    /// - any other post: its own date, or none.
    ///
    /// - `post`: the legacy post.
    #[must_use]
    pub fn day_of(&self, post: &PostDay) -> Option<NaiveDate> {
        let legacy = post.date?;
        if legacy == SENTINEL_DATE {
            return if post.published {
                let signed = self.sentinels.get(&post.id).copied().flatten();
                signed.or(Some(legacy))
            } else {
                None
            };
        }
        if post.created_at < EARLY_DATES_BEFORE {
            return legacy.checked_add_days(Days::new(1)).or(post.date);
        }
        Some(legacy)
    }
}

#[cfg(test)]
mod tests {
    use chrono::Datelike as _;
    use proptest::{collection, prelude::*};

    use super::*;
    use crate::domain::{
        budapest,
        import_mysql::{
            defects::{Decision, DefectDetector, DefectOutcome, DefectRecord, DefectsPart},
            options::Mode,
            resolutions::{ResolutionFile, parse},
        },
    };

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("a row id")
    }

    fn day(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date")
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("RFC 3339")
    }

    /// A post of the synthetic source.
    fn post(id_number: u32, created_at: &str, date: Option<&str>, published: bool) -> PostDay {
        PostDay {
            id: id(id_number),
            created_at: instant(created_at),
            date: date.map(day),
            published,
        }
    }

    /// The sentinel on a draft or a published post, as D5's precondition
    /// reads it.
    fn sentinel_on(published: bool) -> Value {
        Value::PostDate {
            date: Some(SENTINEL_DATE),
            published,
        }
    }

    /// The synthetic source: the shapes of public-api.md §17.2 and the
    /// edges of both rules.
    ///
    /// - 21: published, created 2021-10-01 10:00 UTC, dated 2021-09-30 (D1).
    /// - 22: a draft created before the cut-off with a real date (D1).
    /// - 23: created one second before the cut-off (D1).
    /// - 24: created at the cut-off, which D1 leaves alone.
    /// - 65: a draft dated 1970-01-01 (D5).
    /// - 66: a draft without a date, which neither rule finds.
    /// - 67: an early draft with the sentinel: D5's, not D1's.
    /// - 68: an early published post with the sentinel: D5's too, which
    ///   keeps the date that its entry gives (research: DECISIONS R53
    ///   (D233)).
    fn source() -> Vec<PostDay> {
        vec![
            post(21, "2021-10-01T10:00:00Z", Some("2021-09-30"), true),
            post(22, "2019-03-01T08:00:00Z", Some("2019-03-02"), false),
            post(23, "2022-01-20T23:59:59Z", Some("2022-01-21"), true),
            post(24, "2022-01-21T00:00:00Z", Some("2022-01-21"), true),
            post(65, "2023-05-01T08:00:00Z", Some("1970-01-01"), false),
            post(66, "2020-05-01T08:00:00Z", None, false),
            post(67, "2018-05-01T08:00:00Z", Some("1970-01-01"), false),
            post(68, "2018-06-01T08:00:00Z", Some("1970-01-01"), true),
        ]
    }

    fn file(text: &str) -> ResolutionFile {
        parse(text).unwrap_or_else(|errors| panic!("a valid synthetic file: {errors}"))
    }

    /// Every entry that the synthetic source needs.
    const SIGNED: &str = "version = 1
[[post_date_shift]]
post_id = 21
expect_date = 2021-09-30
[[post_date_shift]]
post_id = 22
expect_date = 2019-03-02
[[post_date_shift]]
post_id = 23
expect_date = 2022-01-21
[[post_sentinel_date]]
post_id = 65
expect_date = 1970-01-01
[[post_sentinel_date]]
post_id = 67
expect_date = 1970-01-01
[[post_sentinel_date]]
post_id = 68
expect_date = 1970-01-01
set_date = 2018-06-01
";

    #[test]
    fn the_cut_off_is_the_start_of_2022_01_21_in_utc() {
        assert_eq!(EARLY_DATES_BEFORE, instant("2022-01-21T00:00:00Z"));
    }

    #[test]
    fn d1_finds_early_posts_with_a_real_date_and_proposes_the_next_day() {
        let instances = EarlyDates.detect(&source());
        let found: Vec<(Subject, Value, Option<Value>, Vec<PublicPath>)> = instances
            .into_iter()
            .map(|instance| {
                (
                    instance.subject,
                    instance.found,
                    instance.proposed.map(|proposal| proposal.shown),
                    instance.paths,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                (
                    Subject::Post(id(21)),
                    Value::Date(day("2021-09-30")),
                    Some(Value::Date(day("2021-10-01"))),
                    vec![PublicPath::Post(id(21))],
                ),
                // A draft has no page on the live site.
                (
                    Subject::Post(id(22)),
                    Value::Date(day("2019-03-02")),
                    Some(Value::Date(day("2019-03-03"))),
                    vec![],
                ),
                (
                    Subject::Post(id(23)),
                    Value::Date(day("2022-01-21")),
                    Some(Value::Date(day("2022-01-22"))),
                    vec![PublicPath::Post(id(23))],
                ),
            ]
        );
    }

    #[test]
    fn d5_finds_every_post_with_the_sentinel_and_proposes_no_date_for_a_draft_only() {
        let instances = SentinelDates.detect(&source());
        let found: Vec<(Subject, Value, Option<Value>, Vec<PublicPath>)> = instances
            .into_iter()
            .map(|instance| {
                (
                    instance.subject,
                    instance.found,
                    instance.proposed.map(|proposal| proposal.shown),
                    instance.paths,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                // A draft has no live page, and its default is no date.
                (
                    Subject::Post(id(65)),
                    sentinel_on(false),
                    Some(Value::Null),
                    vec![]
                ),
                (
                    Subject::Post(id(67)),
                    sentinel_on(false),
                    Some(Value::Null),
                    vec![]
                ),
                // A published post has its page, and no default: only its
                // entry gives the date it keeps.
                (
                    Subject::Post(id(68)),
                    sentinel_on(true),
                    None,
                    vec![PublicPath::Post(id(68))],
                ),
            ]
        );
    }

    #[test]
    fn signed_entries_resolve_every_instance_in_both_modes() {
        let signed = file(SIGNED);
        for mode in [Mode::DryRun, Mode::Apply] {
            let detector = DefectDetector::new(mode, &signed);
            let mut part = DefectsPart::default();
            let early = detector
                .run(&EarlyDates, &source(), &mut part)
                .expect("every D1 instance is signed");
            let sentinels = detector
                .run(&SentinelDates, &source(), &mut part)
                .expect("every D5 instance is signed");
            assert!(
                part.records()
                    .iter()
                    .all(|record| record.outcome == DefectOutcome::Covered),
                "{mode:?}: {:?}",
                part.records()
            );
            part.conclude().expect("no problem");
            assert_eq!(
                sentinels.get(&Subject::Post(id(68))),
                Some(&Decision::Entry(SentinelResolution::Date(day(
                    "2018-06-01"
                ))))
            );
            let dates = PostDates::new(&early, &sentinels);
            let written: Vec<Option<NaiveDate>> = source()
                .iter()
                .map(|row| dates.day_of(row.id, row.date))
                .collect();
            assert_eq!(
                written,
                [
                    Some(day("2021-10-01")),
                    Some(day("2019-03-03")),
                    Some(day("2022-01-22")),
                    Some(day("2022-01-21")),
                    None,
                    None,
                    None,
                    // The published post keeps the date that its entry
                    // gives, never the sentinel.
                    Some(day("2018-06-01")),
                ],
                "{mode:?}"
            );
            assert_eq!(
                dates.resolved(),
                ResolvedIds::from([
                    (DefectId::D1, BTreeSet::from([21, 22, 23])),
                    (DefectId::D5, BTreeSet::from([65, 67, 68])),
                ])
            );
            // The report and the sheet show the entry's date.
            let shown: Vec<Option<&Value>> = part
                .records()
                .iter()
                .filter(|record| record.defect == DefectId::D5)
                .map(|record| record.proposed.as_ref())
                .collect();
            assert_eq!(
                shown,
                [
                    Some(&Value::Null),
                    Some(&Value::Null),
                    Some(&Value::Date(day("2018-06-01")))
                ]
            );
        }
    }

    #[test]
    fn without_entries_a_dry_run_applies_the_defaults_and_apply_stops_at_the_first() {
        let empty = ResolutionFile::default();
        let mut part = DefectsPart::default();
        let detector = DefectDetector::new(Mode::DryRun, &empty);
        let early = detector
            .run(&EarlyDates, &source(), &mut part)
            .expect("a dry run goes on");
        let sentinels = detector
            .run(&SentinelDates, &source(), &mut part)
            .expect("a dry run goes on");
        assert_eq!(
            early.get(&Subject::Post(id(21))),
            Some(&Decision::Default(day("2021-10-01")))
        );
        assert_eq!(
            sentinels.get(&Subject::Post(id(65))),
            Some(&Decision::Default(SentinelResolution::NoDate))
        );
        // No default dates the published post: the dry run keeps its
        // source value in the rows it rolls back, and lists it.
        assert_eq!(sentinels.get(&Subject::Post(id(68))), Some(&Decision::Kept));
        let dates = PostDates::new(&early, &sentinels);
        assert_eq!(
            dates.day_of(id(21), Some(day("2021-09-30"))),
            Some(day("2021-10-01"))
        );
        assert_eq!(dates.day_of(id(65), Some(SENTINEL_DATE)), None);
        assert_eq!(
            dates.day_of(id(68), Some(SENTINEL_DATE)),
            Some(SENTINEL_DATE)
        );
        assert_eq!(
            dates.resolved(),
            ResolvedIds::from([
                (DefectId::D1, BTreeSet::from([21, 22, 23])),
                (DefectId::D5, BTreeSet::from([65, 67])),
            ])
        );
        let record = part
            .records()
            .iter()
            .find(|record| record.subject == Subject::Post(id(68)))
            .expect("the published post is listed");
        assert_eq!(
            (
                record.outcome,
                &record.paths,
                &record.found,
                &record.proposed
            ),
            (
                DefectOutcome::Uncovered,
                &vec![PublicPath::Post(id(68))],
                &Some(sentinel_on(true)),
                &None
            )
        );
        let problems = part.conclude().expect_err("six uncovered instances");
        assert_eq!((problems.uncovered, problems.refused), (6, 0));
        assert_eq!(
            problems.lines[0],
            "D1 post 21 is not covered by the resolution file (its source value is 2021-09-30): \
             add a post_date_shift entry for it once the editors have signed it \
             (data-migration.md §8.2)"
        );
        assert_eq!(
            problems.lines[3],
            "D5 post 65 is not covered by the resolution file (its source value is 1970-01-01 \
             on a draft): add a post_sentinel_date entry for it once the editors have signed it \
             (data-migration.md §8.2)"
        );
        assert_eq!(
            problems.lines[5],
            "D5 post 68 is not covered by the resolution file (its source value is 1970-01-01 \
             on a published post): add a post_sentinel_date entry for it once the editors have \
             signed it (data-migration.md §8.2)"
        );

        let mut part = DefectsPart::default();
        let refusal = DefectDetector::new(Mode::Apply, &empty)
            .run(&EarlyDates, &source(), &mut part)
            .expect_err("apply stops at post 21");
        assert!(
            refusal
                .to_string()
                .starts_with("refusing to import: D1 post 21 is not covered"),
            "{refusal}"
        );
        let refusal = DefectDetector::new(Mode::Apply, &empty)
            .run(&SentinelDates, &source(), &mut part)
            .expect_err("apply stops at post 65");
        assert!(
            refusal
                .to_string()
                .starts_with("refusing to import: D5 post 65 is not covered"),
            "{refusal}"
        );
    }

    /// research: DECISIONS R53 (D233): with the drafts signed, `apply`
    /// stops at the published post, which is never imported with the
    /// placeholder or without a date.
    #[test]
    fn with_the_drafts_signed_apply_stops_at_the_published_post() {
        let drafts_only = file(
            "version = 1
[[post_sentinel_date]]
post_id = 65
expect_date = 1970-01-01
[[post_sentinel_date]]
post_id = 67
expect_date = 1970-01-01
",
        );
        // A dry run resolves the drafts as signed and lists the published
        // post, whose source date it keeps in the rows it rolls back.
        let mut part = DefectsPart::default();
        let decisions = DefectDetector::new(Mode::DryRun, &drafts_only)
            .run(&SentinelDates, &source(), &mut part)
            .expect("a dry run goes on");
        assert_eq!(
            decisions.get(&Subject::Post(id(65))),
            Some(&Decision::Entry(SentinelResolution::NoDate))
        );
        assert_eq!(decisions.get(&Subject::Post(id(68))), Some(&Decision::Kept));
        assert_eq!(part.uncovered(), 1);
        let refusal = DefectDetector::new(Mode::Apply, &drafts_only)
            .run(&SentinelDates, &source(), &mut DefectsPart::default())
            .expect_err("apply stops at post 68");
        assert_eq!(
            refusal.to_string(),
            "refusing to import: D5 post 68 is not covered by the resolution file (its source \
             value is 1970-01-01 on a published post): add a post_sentinel_date entry for it \
             once the editors have signed it (data-migration.md §8.2)"
        );
    }

    #[test]
    fn a_precondition_that_no_longer_holds_names_the_expected_and_the_found_value() {
        // Post 21's date was corrected in the old admin after the sign-off;
        // post 30 was signed but has since been deleted; draft 66 was signed
        // for D5, but its date is NULL now; draft 69 got a real date.
        let signed = file(
            "version = 1
[[post_date_shift]]
post_id = 21
expect_date = 2021-09-29
[[post_date_shift]]
post_id = 30
expect_date = 2020-01-01
[[post_sentinel_date]]
post_id = 66
expect_date = 1970-01-01
[[post_sentinel_date]]
post_id = 69
expect_date = 1970-01-01
",
        );
        let mut rows = source();
        rows.push(post(69, "2023-01-01T08:00:00Z", Some("2024-02-03"), false));
        let detector = DefectDetector::new(Mode::DryRun, &signed);
        let mut part = DefectsPart::default();
        let early = detector
            .run(&EarlyDates, &rows, &mut part)
            .expect("a dry run goes on");
        let sentinels = detector
            .run(&SentinelDates, &rows, &mut part)
            .expect("a dry run goes on");
        // The changed post takes the default; the stale entries change
        // nothing.
        assert_eq!(
            early.get(&Subject::Post(id(21))),
            Some(&Decision::Default(day("2021-10-01")))
        );
        let dates = PostDates::new(&early, &sentinels);
        assert_eq!(dates.day_of(id(66), None), None);
        assert_eq!(
            dates.day_of(id(69), Some(day("2024-02-03"))),
            Some(day("2024-02-03"))
        );
        let problems: Vec<String> = part
            .records()
            .iter()
            .filter_map(DefectRecord::problem)
            .collect();
        for expected in [
            "D1 post 21: the precondition of post_date_shift[1] does not hold: expect_date is \
             2021-09-29, but the source has 2021-09-30. The row changed since the sign-off: sign \
             the entry again (data-migration.md §8.2)",
            "D1 post 30: post_date_shift[2] covers it, but the D1 rule no longer finds it \
             (expect_date is 2020-01-01, the source has no such row): the row is gone, so remove \
             the entry (data-migration.md §8.2)",
            "D5 post 66: post_sentinel_date[1] covers it, but the D5 rule no longer finds it \
             (expect_date is 1970-01-01 on a draft, the source has none on a draft): the row no \
             longer has the defect, so remove the entry or sign it again (data-migration.md \
             §8.2)",
            "D5 post 69: post_sentinel_date[2] covers it, but the D5 rule no longer finds it \
             (expect_date is 1970-01-01 on a draft, the source has 2024-02-03 on a draft): the \
             row no longer has the defect, so remove the entry or sign it again \
             (data-migration.md §8.2)",
        ] {
            assert!(
                problems.iter().any(|problem| problem == expected),
                "{expected} in {problems:#?}"
            );
        }

        let refusal = DefectDetector::new(Mode::Apply, &signed)
            .run(&EarlyDates, &rows, &mut DefectsPart::default())
            .expect_err("apply stops at post 21");
        assert_eq!(
            refusal.to_string(),
            "refusing to import: D1 post 21: the precondition of post_date_shift[1] does not \
             hold: expect_date is 2021-09-29, but the source has 2021-09-30. The row changed \
             since the sign-off: sign the entry again (data-migration.md §8.2)"
        );
    }

    /// research: DECISIONS R53 (D233). Post 68 was a draft when the editors
    /// signed its entry, and has been published since; draft 65 was signed
    /// as a published post and is a draft again. Neither entry holds: a
    /// dry run gives the draft its default, keeps the published post's
    /// source date (no default dates it), lists both and fails at its end,
    /// and `apply` stops at the first, each with a message that says which
    /// state the entry and the post have and how they can have parted.
    #[test]
    fn an_entry_signed_in_the_other_state_no_longer_holds() {
        let signed = file(
            "version = 1
[[post_sentinel_date]]
post_id = 65
expect_date = 1970-01-01
set_date = 2023-05-01
[[post_sentinel_date]]
post_id = 67
expect_date = 1970-01-01
[[post_sentinel_date]]
post_id = 68
expect_date = 1970-01-01
",
        );
        let mut part = DefectsPart::default();
        let sentinels = DefectDetector::new(Mode::DryRun, &signed)
            .run(&SentinelDates, &source(), &mut part)
            .expect("a dry run goes on");
        let outcomes: Vec<(&Subject, DefectOutcome)> = part
            .records()
            .iter()
            .map(|record| (&record.subject, record.outcome))
            .collect();
        assert_eq!(
            outcomes,
            [
                (&Subject::Post(id(65)), DefectOutcome::Changed),
                (&Subject::Post(id(67)), DefectOutcome::Covered),
                (&Subject::Post(id(68)), DefectOutcome::Changed),
            ]
        );
        assert_eq!(
            sentinels.get(&Subject::Post(id(65))),
            Some(&Decision::Default(SentinelResolution::NoDate))
        );
        // The draft's entry never gives the published post no date.
        assert_eq!(sentinels.get(&Subject::Post(id(68))), Some(&Decision::Kept));
        let dates = PostDates::new(&no_d1(), &sentinels);
        assert_eq!(
            dates.day_of(id(68), Some(SENTINEL_DATE)),
            Some(SENTINEL_DATE)
        );
        let published_since = "D5 post 68: the precondition of post_sentinel_date[3] does not \
                               hold: the entry has no set_date, which states a draft, but the \
                               post is published (expect_date is 1970-01-01 on a draft, the \
                               source has 1970-01-01 on a published post): the post was \
                               published after the sign-off, or the entry lacks its set_date. \
                               A published post keeps a date: sign the entry again with the \
                               date it gets in set_date (data-migration.md §8.1, §8.2)";
        let draft_again = "D5 post 65: the precondition of post_sentinel_date[1] does not hold: \
                           the entry has a set_date, which states a published post, but the \
                           post is a draft (expect_date is 1970-01-01 on a published post, the \
                           source has 1970-01-01 on a draft): the post was made a draft after \
                           the sign-off, or the entry has a set_date that a draft does not take. \
                           A draft gets no date: sign the entry again without set_date \
                           (data-migration.md §8.1, §8.2)";
        let problems = part.conclude().expect_err("two entries no longer hold");
        assert_eq!((problems.uncovered, problems.refused), (0, 2));
        assert_eq!(problems.lines, [draft_again, published_since]);

        let refusal = DefectDetector::new(Mode::Apply, &signed)
            .run(&SentinelDates, &source(), &mut DefectsPart::default())
            .expect_err("apply stops at post 65");
        assert_eq!(
            refusal.to_string(),
            format!("refusing to import: {draft_again}")
        );
        // Re-signed with only the published post's draft entry left, apply
        // stops there.
        let draft_entry = file(
            "version = 1
[[post_sentinel_date]]
post_id = 65
expect_date = 1970-01-01
[[post_sentinel_date]]
post_id = 67
expect_date = 1970-01-01
[[post_sentinel_date]]
post_id = 68
expect_date = 1970-01-01
",
        );
        let refusal = DefectDetector::new(Mode::Apply, &draft_entry)
            .run(&SentinelDates, &source(), &mut DefectsPart::default())
            .expect_err("apply stops at post 68");
        assert_eq!(
            refusal.to_string(),
            format!("refusing to import: {published_since}")
        );
    }

    #[test]
    fn the_day_after_the_last_day_is_the_last_day() {
        assert_eq!(day_after(day("2021-09-30")), day("2021-10-01"));
        assert_eq!(day_after(day("2020-02-28")), day("2020-02-29"));
        assert_eq!(day_after(day("2021-12-31")), day("2022-01-01"));
        assert_eq!(day_after(NaiveDate::MAX), NaiveDate::MAX);
    }

    #[test]
    fn no_decision_keeps_the_legacy_day_and_changes_no_id() {
        let dates = PostDates::default();
        for legacy in [None, Some(SENTINEL_DATE), Some(day("2019-05-02"))] {
            assert_eq!(dates.day_of(id(4), legacy), legacy);
        }
        assert_eq!(dates.resolved(), ResolvedIds::new());
    }

    #[test]
    fn a_resolution_writes_its_day_and_shows_it() {
        assert_eq!(SentinelResolution::NoDate.day(), None);
        assert_eq!(
            SentinelResolution::NoDate.proposal(),
            Proposal {
                resolution: SentinelResolution::NoDate,
                shown: Value::Null,
            }
        );
        let date = day("2018-06-01");
        assert_eq!(SentinelResolution::Date(date).day(), Some(date));
        assert_eq!(
            SentinelResolution::Date(date).proposal().shown,
            Value::Date(date)
        );
    }

    /// Any synthetic post's creation, as hours from the cut-off, its date
    /// (none, the sentinel or a real day) and whether it is published.
    fn any_post() -> impl Strategy<Value = (i64, Option<NaiveDate>, bool)> {
        (
            -400_i64..400,
            prop_oneof![
                Just(None),
                Just(Some(SENTINEL_DATE)),
                (0_i64..20_000)
                    .prop_map(|days| Some(day("1990-01-01") + chrono::TimeDelta::days(days))),
            ],
            any::<bool>(),
        )
    }

    /// Any calendar day that chrono holds but its last, from its first,
    /// `NaiveDate::MIN`, through every leap rule, to the day before
    /// `NaiveDate::MAX`.
    fn any_day_but_the_last() -> impl Strategy<Value = NaiveDate> {
        (NaiveDate::MIN.num_days_from_ce()..NaiveDate::MAX.num_days_from_ce()).prop_map(|days| {
            NaiveDate::from_num_days_from_ce_opt(days).expect("a day between MIN and MAX")
        })
    }

    /// Any day that a D5 entry can give a published post: one that a post
    /// can store, and not the sentinel (the validation of the resolution
    /// file).
    fn any_set_date() -> impl Strategy<Value = NaiveDate> {
        (0_i64..60_000)
            .prop_map(|days| day("1960-01-01") + chrono::TimeDelta::days(days))
            .prop_filter("a day that a post can store", |date| {
                *date != SENTINEL_DATE && budapest::date_to_stored_midnight(*date).is_ok()
            })
    }

    proptest! {
        /// `day_after` gives every day but chrono's last the calendar day
        /// that follows it: exactly one day later, across every month's
        /// and year's end and every leap day.
        #[test]
        fn the_day_after_is_one_day_later(day in any_day_but_the_last()) {
            let next = day_after(day);
            prop_assert!(next > day);
            prop_assert_eq!(next - day, chrono::TimeDelta::days(1));
            prop_assert_eq!(next.pred_opt(), Some(day));
        }

        /// D1 and D5 never find the same post, D1 finds exactly the early
        /// posts with a real date and D5 exactly the posts with the
        /// sentinel, a draft or published; without entries, a dry run
        /// writes every D1 post one day later, every D5 draft without a
        /// date, every D5 published post with its source date (it has no
        /// default) and every other post with its legacy day, and the
        /// activity entry names exactly the posts it changed.
        #[test]
        fn the_rules_split_the_posts_and_the_defaults_give_each_its_day(
            posts in collection::btree_map(1_u32..200, any_post(), 0..30),
        ) {
            let rows: Vec<PostDay> = posts
                .into_iter()
                .map(|(number, (hours, date, published))| PostDay {
                    id: id(number),
                    created_at: EARLY_DATES_BEFORE + chrono::TimeDelta::hours(hours),
                    date,
                    published,
                })
                .collect();
            let mut part = DefectsPart::default();
            let empty = ResolutionFile::default();
            let detector = DefectDetector::new(Mode::DryRun, &empty);
            let early = detector.run(&EarlyDates, &rows, &mut part).expect("a dry run");
            let sentinels = detector.run(&SentinelDates, &rows, &mut part).expect("a dry run");
            let dates = PostDates::new(&early, &sentinels);
            let mut changed = ResolvedIds::new();
            for row in &rows {
                let subject = Subject::Post(row.id);
                let is_early = row.created_at < EARLY_DATES_BEFORE
                    && row.date.is_some_and(|date| date != SENTINEL_DATE);
                let is_sentinel = row.date == Some(SENTINEL_DATE);
                prop_assert!(!(is_early && is_sentinel));
                prop_assert_eq!(early.get(&subject).is_some(), is_early);
                prop_assert_eq!(sentinels.get(&subject).is_some(), is_sentinel);
                let written = dates.day_of(row.id, row.date);
                if is_early {
                    let legacy = row.date.expect("a real date");
                    prop_assert_eq!(written, Some(day_after(legacy)));
                    changed.entry(DefectId::D1).or_default().insert(i64::from(row.id.get()));
                } else if is_sentinel && !row.published {
                    prop_assert_eq!(written, None);
                    changed.entry(DefectId::D5).or_default().insert(i64::from(row.id.get()));
                } else {
                    // A published post with the sentinel too: nothing
                    // decides its date without an entry.
                    prop_assert_eq!(written, row.date);
                }
                // Only a published post has a page on the live site.
                prop_assert_eq!(row.paths().is_empty(), !row.published);
            }
            prop_assert_eq!(dates.resolved(), changed);
            prop_assert_eq!(part.uncovered(), early.len() + sentinels.len());
        }

        /// A signed entry whose precondition is the source date gives D1's
        /// post the day after it, in both modes, and so does the default.
        #[test]
        fn an_entry_and_the_default_give_the_same_day(
            days in 0_i64..20_000,
            apply in any::<bool>(),
        ) {
            let legacy = day("1990-01-01") + chrono::TimeDelta::days(days);
            let rows = [PostDay {
                id: id(7),
                created_at: instant("2020-01-01T00:00:00Z"),
                date: Some(legacy),
                published: true,
            }];
            let signed = file(&format!(
                "version = 1\n[[post_date_shift]]\npost_id = 7\nexpect_date = {}\n",
                legacy.format("%Y-%m-%d")
            ));
            let mode = if apply { Mode::Apply } else { Mode::DryRun };
            let decisions = DefectDetector::new(mode, &signed)
                .run(&EarlyDates, &rows, &mut DefectsPart::default())
                .expect("signed");
            prop_assert_eq!(
                decisions.get(&Subject::Post(id(7))),
                Some(&Decision::Entry(day_after(legacy)))
            );
            let defaults = DefectDetector::new(Mode::DryRun, &ResolutionFile::default())
                .run(&EarlyDates, &rows, &mut DefectsPart::default())
                .expect("a dry run");
            prop_assert_eq!(
                defaults.get(&Subject::Post(id(7))),
                Some(&Decision::Default(day_after(legacy)))
            );
        }

        /// A D5 post, created at any time, draft or published: an entry
        /// signed in the post's state resolves it in both modes, a draft to
        /// no date and a published post to the entry's date; an entry
        /// signed in the other state never applies its resolution, so a
        /// published post is never imported without a date and a draft
        /// never gets a published post's date. `apply` stops at it, and a
        /// dry run gives a draft its default and a published post its
        /// source date.
        #[test]
        fn an_entry_resolves_a_d5_post_only_in_the_state_it_was_signed_in(
            hours in -400_i64..400,
            published in any::<bool>(),
            signed_published in any::<bool>(),
            set_date in any_set_date(),
            apply in any::<bool>(),
        ) {
            let rows = [PostDay {
                id: id(7),
                created_at: EARLY_DATES_BEFORE + chrono::TimeDelta::hours(hours),
                date: Some(SENTINEL_DATE),
                published,
            }];
            let entry = PostSentinelDate {
                post_id: id(7),
                set_date: signed_published.then_some(set_date),
            };
            let signed = file(&ResolutionFile {
                post_sentinel_date: vec![entry],
                ..ResolutionFile::default()
            }.to_toml());
            let mode = if apply { Mode::Apply } else { Mode::DryRun };
            let mut part = DefectsPart::default();
            let ran = DefectDetector::new(mode, &signed).run(&SentinelDates, &rows, &mut part);
            let subject = Subject::Post(id(7));
            if published == signed_published {
                let decisions = ran.expect("signed in the post's state");
                let expected = if published {
                    SentinelResolution::Date(set_date)
                } else {
                    SentinelResolution::NoDate
                };
                prop_assert_eq!(decisions.get(&subject), Some(&Decision::Entry(expected)));
                let dates = PostDates::new(&no_d1(), &decisions);
                prop_assert_eq!(dates.day_of(id(7), Some(SENTINEL_DATE)), expected.day());
            } else if apply {
                let refusal = ran.expect_err("apply stops at the changed post");
                let states = if published {
                    "the entry has no set_date, which states a draft, but the post is published"
                } else {
                    "the entry has a set_date, which states a published post, but the post is a \
                     draft"
                };
                prop_assert!(refusal.to_string().contains(states), "{}", refusal);
            } else {
                let decisions = ran.expect("a dry run goes on");
                let expected = if published {
                    Decision::Kept
                } else {
                    Decision::Default(SentinelResolution::NoDate)
                };
                prop_assert_eq!(decisions.get(&subject), Some(&expected));
                prop_assert_eq!(part.records()[0].outcome, DefectOutcome::Changed);
            }
            // No resolution leaves a published post without a date or
            // gives it the placeholder.
            if published && let Ok(decisions) = DefectDetector::new(Mode::DryRun, &signed)
                .run(&SentinelDates, &rows, &mut DefectsPart::default())
            {
                let dates = PostDates::new(&no_d1(), &decisions);
                let written = dates.day_of(id(7), Some(SENTINEL_DATE));
                prop_assert!(written.is_some());
                prop_assert!(written == Some(SENTINEL_DATE) || written == Some(set_date));
            }
        }
    }

    #[test]
    fn the_signed_dates_follow_the_two_rules_from_the_legacy_row_alone() {
        let signed = SignedDates::new(&[
            PostSentinelDate {
                post_id: id(65),
                set_date: None,
            },
            PostSentinelDate {
                post_id: id(68),
                set_date: Some(day("2020-05-06")),
            },
            // Signed for a published post that is a draft now, and for a
            // draft that is published now: neither holds.
            PostSentinelDate {
                post_id: id(67),
                set_date: Some(day("2020-05-07")),
            },
            PostSentinelDate {
                post_id: id(80),
                set_date: None,
            },
        ]);
        let early = "2022-01-20T23:59:59Z";
        for (post, expected) in [
            // D1, on a published post and on a draft, over a month's end.
            (
                post(21, early, Some("2021-09-30"), true),
                Some("2021-10-01"),
            ),
            (
                post(22, early, Some("2020-02-28"), false),
                Some("2020-02-29"),
            ),
            // At the cut-off, and a post without a date.
            (
                post(24, "2022-01-21T00:00:00Z", Some("2022-01-21"), true),
                Some("2022-01-21"),
            ),
            (post(66, early, None, false), None),
            // D5: signed for the post as it is, and unsigned.
            (post(65, early, Some("1970-01-01"), false), None),
            (
                post(68, early, Some("1970-01-01"), true),
                Some("2020-05-06"),
            ),
            (post(67, early, Some("1970-01-01"), false), None),
            (
                post(80, early, Some("1970-01-01"), true),
                Some("1970-01-01"),
            ),
            (
                post(81, early, Some("1970-01-01"), true),
                Some("1970-01-01"),
            ),
        ] {
            assert_eq!(signed.day_of(&post), expected.map(day), "{post:?}");
        }
    }

    proptest! {
        /// The second reading of D1 and D5, which V11 compares the stored
        /// dates with, gives every post the day that the detector's decisions
        /// give it, whatever the posts and the entries are.
        #[test]
        fn the_signed_dates_are_those_that_the_detector_decides(
            posts in collection::vec(
                (
                    -400_i64..400,
                    proptest::option::of(prop_oneof![
                        Just(SENTINEL_DATE),
                        any_set_date(),
                    ]),
                    any::<bool>(),
                    proptest::option::of(proptest::option::of(any_set_date())),
                ),
                0..12,
            ),
        ) {
            let mut rows = Vec::new();
            let mut entries = Vec::new();
            for (number, (hours, date, published, entry)) in (1_u32..).zip(posts) {
                rows.push(PostDay {
                    id: id(number),
                    created_at: EARLY_DATES_BEFORE + chrono::TimeDelta::hours(hours),
                    date,
                    published,
                });
                if let Some(set_date) = entry {
                    entries.push(PostSentinelDate { post_id: id(number), set_date });
                }
            }
            let signed = SignedDates::new(&entries);
            let resolutions = ResolutionFile {
                post_sentinel_date: entries,
                ..ResolutionFile::default()
            };
            let detector = DefectDetector::new(Mode::DryRun, &resolutions);
            let mut part = DefectsPart::default();
            let early = detector.run(&EarlyDates, &rows, &mut part).expect("a dry run");
            let sentinels = detector.run(&SentinelDates, &rows, &mut part).expect("a dry run");
            let decided = PostDates::new(&early, &sentinels);
            for row in &rows {
                prop_assert_eq!(signed.day_of(row), decided.day_of(row.id, row.date), "{:?}", row);
            }
        }
    }

    /// The D1 decisions of a run over no row, which decide nothing, for
    /// the D5 tests that hand [`PostDates::new`] only D5's.
    fn no_d1() -> Decisions<NaiveDate> {
        DefectDetector::new(Mode::DryRun, &ResolutionFile::default())
            .run(&EarlyDates, &[], &mut DefectsPart::default())
            .expect("no row")
    }
}
