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
//! - **D5, the 1970 sentinel on drafts** ([`SentinelDates`], parity
//!   POS-H14). backend2's fix 13 wrote `1970-01-01` ([`SENTINEL_DATE`]) into
//!   the drafts that had no date. A draft is an instance when its date is the
//!   sentinel; the precondition of its `[[post_sentinel_date]]` entry is that
//!   source value, and the resolution, and the default, is no date at all
//!   ([`NoDate`]). A published post is never one: §8.1 names drafts only,
//!   and the table's CHECK keeps a date on every published post.
//!
//! Both defects need an entry for every instance
//! ([`super::defects::EntryPolicy::Required`]): without one, a dry run
//! applies the default, lists the post and fails at its end, while `apply`
//! stops at the first. A draft whose date is NULL in the source is no
//! instance of either: it is imported without a date, like the drafts that
//! D5 resolves, and all of them are listed with the exemption
//! `date_required` (§4.3). The admin asks for a date at the next save of
//! each, prefilled with today's (ADR 0018 §1.3).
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
//! `expect_date` records (`super::signoff`).
//!
//! The rules read only a post's id, its creation instant, its day and
//! whether it is published ([`PostDay`]), never a title or another value
//! that could reach the report.

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use chrono::{DateTime, NaiveDate, Utc};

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

    /// Whether D5 finds the post: a draft dated with the sentinel.
    #[must_use]
    pub fn has_sentinel(&self) -> bool {
        !self.published && self.date == Some(SENTINEL_DATE)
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

    /// The post's date as a precondition compares it: the day, or
    /// [`Value::Null`] for none.
    fn found(&self) -> Value {
        self.date.map_or(Value::Null, Value::Date)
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

/// D5's resolution: the draft is imported without a date (`posts.date` is
/// NULL), which the report shows as `none` and the sign-off sheet as
/// „dátum nélkül” (`super::signoff`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoDate;

impl NoDate {
    /// The resolution as the report and the sign-off sheet show it.
    const fn proposal() -> Proposal<Self> {
        Proposal {
            resolution: Self,
            shown: Value::Null,
        }
    }
}

/// The date of the post that `subject` names in `rows`, in the form of an
/// entry's `expect_date`, or `None` when no row is that post.
fn found_date(rows: &[PostDay], subject: &Subject) -> Option<Value> {
    let Subject::Post(id) = subject else {
        return None;
    };
    rows.iter().find(|row| row.id == *id).map(PostDay::found)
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

/// The D5 rule (data-migration.md §8.1, parity POS-H14): a draft whose date
/// is the 1970 sentinel has no date. Its instance's precondition is the
/// sentinel, and its default no date, as an entry's resolution is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SentinelDates;

impl DefectRule for SentinelDates {
    type Row = PostDay;
    type Entry = PostSentinelDate;
    type Resolution = NoDate;
    const DEFECT: DefectId = DefectId::D5;

    /// Every draft dated with the sentinel, without a public page (a
    /// draft's is its preview link), and no date as the proposed default.
    fn detect(&self, rows: &[PostDay]) -> Vec<Instance<NoDate>> {
        rows.iter()
            .filter(|row| row.has_sentinel())
            .map(|row| {
                Instance::new(Subject::Post(row.id), Value::Date(SENTINEL_DATE))
                    .with_paths(row.paths())
                    .with_proposed(NoDate::proposal())
            })
            .collect()
    }

    /// The post's date, whatever it is now (a real day, a NULL, or the
    /// sentinel of a post that was published since), or `None` when the
    /// post is gone.
    fn found(&self, rows: &[PostDay], subject: &Subject) -> Option<Value> {
        found_date(rows, subject)
    }

    /// No date, whatever the entry: its precondition is always the
    /// sentinel ([`PostSentinelDate`]).
    fn resolution(&self, _entry: &PostSentinelDate) -> Proposal<NoDate> {
        NoDate::proposal()
    }
}

/// The days that a run of [`EarlyDates`] and [`SentinelDates`] decided, by
/// post: the posts step hands it to `LegacyPost::import`, which writes each
/// post with the day it says ([`Self::day_of`]).
///
/// The decisions are the detector's: an entry's resolution, the default
/// that a dry run applies to an instance without a valid entry, or nothing
/// where the source value is kept. A post that neither rule found keeps its
/// legacy day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostDates {
    /// The posts that D1 moves, with their new day.
    shifted: BTreeMap<NonZeroU32, NaiveDate>,
    /// The drafts that D5 leaves without a date.
    cleared: BTreeSet<NonZeroU32>,
}

impl PostDates {
    /// The days that the two runs decided.
    ///
    /// - `early`: what the detector decided for D1 ([`EarlyDates`]).
    /// - `sentinels`: what it decided for D5 ([`SentinelDates`]).
    #[must_use]
    pub fn new(early: &Decisions<NaiveDate>, sentinels: &Decisions<NoDate>) -> Self {
        let post = |subject: &Subject| match subject {
            Subject::Post(id) => Some(*id),
            _ => None,
        };
        Self {
            shifted: early
                .iter()
                .filter_map(|(subject, decision)| Some((post(subject)?, *decision.resolution()?)))
                .collect(),
            cleared: sentinels
                .iter()
                .filter(|(_, decision)| decision.resolution().is_some())
                .filter_map(|(subject, _)| post(subject))
                .collect(),
        }
    }

    /// The day that the import writes for the post `id`: D1's new day, no
    /// day after D5, otherwise `legacy`.
    ///
    /// - `id`: the post.
    /// - `legacy`: its day as the source holds it.
    #[must_use]
    pub fn day_of(&self, id: NonZeroU32, legacy: Option<NaiveDate>) -> Option<NaiveDate> {
        if self.cleared.contains(&id) {
            return None;
        }
        self.shifted.get(&id).copied().or(legacy)
    }

    /// The ids that each resolution changed, for the posts' `import`
    /// activity entry (data-migration.md §5.4): D1's and D5's, each only
    /// when it changed one.
    #[must_use]
    pub fn resolved(&self) -> ResolvedIds {
        let shifted: BTreeSet<i64> = self.shifted.keys().map(|id| id.get().into()).collect();
        let cleared: BTreeSet<i64> = self.cleared.iter().map(|id| id.get().into()).collect();
        [(DefectId::D1, shifted), (DefectId::D5, cleared)]
            .into_iter()
            .filter(|(_, changed)| !changed.is_empty())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono::Datelike as _;
    use proptest::{collection, prelude::*};

    use super::*;
    use crate::domain::import_mysql::{
        defects::{Decision, DefectDetector, DefectOutcome, DefectRecord, DefectsPart},
        options::Mode,
        resolutions::{ResolutionFile, parse},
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
    /// - 68: a published post with the sentinel, which §8.1 does not name.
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
    fn d5_finds_drafts_with_the_sentinel_and_proposes_no_date() {
        let instances = SentinelDates.detect(&source());
        assert_eq!(
            instances
                .iter()
                .map(|instance| &instance.subject)
                .collect::<Vec<_>>(),
            [&Subject::Post(id(65)), &Subject::Post(id(67))]
        );
        for instance in instances {
            assert_eq!(instance.found, Value::Date(SENTINEL_DATE));
            assert_eq!(instance.paths, Vec::new(), "a draft has no live page");
            assert_eq!(instance.proposed, Some(NoDate::proposal()));
        }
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
                    Some(SENTINEL_DATE),
                ],
                "{mode:?}"
            );
            assert_eq!(
                dates.resolved(),
                ResolvedIds::from([
                    (DefectId::D1, BTreeSet::from([21, 22, 23])),
                    (DefectId::D5, BTreeSet::from([65, 67])),
                ])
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
            Some(&Decision::Default(NoDate))
        );
        let dates = PostDates::new(&early, &sentinels);
        assert_eq!(
            dates.day_of(id(21), Some(day("2021-09-30"))),
            Some(day("2021-10-01"))
        );
        assert_eq!(dates.day_of(id(65), Some(SENTINEL_DATE)), None);
        let problems = part.conclude().expect_err("five uncovered instances");
        assert_eq!((problems.uncovered, problems.refused), (5, 0));
        assert_eq!(
            problems.lines[0],
            "D1 post 21 is not covered by the resolution file (its source value is 2021-09-30): \
             add a post_date_shift entry for it once the editors have signed it \
             (data-migration.md §8.2)"
        );
        assert_eq!(
            problems.lines[3],
            "D5 post 65 is not covered by the resolution file (its source value is 1970-01-01): \
             add a post_sentinel_date entry for it once the editors have signed it \
             (data-migration.md §8.2)"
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
             (expect_date is 1970-01-01, the source has none): the row no longer has the defect, \
             so remove the entry or sign it again (data-migration.md §8.2)",
            "D5 post 69: post_sentinel_date[2] covers it, but the D5 rule no longer finds it \
             (expect_date is 1970-01-01, the source has 2024-02-03): the row no longer has the \
             defect, so remove the entry or sign it again (data-migration.md §8.2)",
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
        /// posts with a real date and D5 exactly the drafts with the
        /// sentinel; without entries, a dry run writes every D1 post one day
        /// later, every D5 draft without a date, and every other post with
        /// its legacy day, and the activity entry names exactly the posts it
        /// changed.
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
                let is_sentinel = !row.published && row.date == Some(SENTINEL_DATE);
                prop_assert!(!(is_early && is_sentinel));
                prop_assert_eq!(early.get(&subject).is_some(), is_early);
                prop_assert_eq!(sentinels.get(&subject).is_some(), is_sentinel);
                let written = dates.day_of(row.id, row.date);
                if is_early {
                    let legacy = row.date.expect("a real date");
                    prop_assert_eq!(written, Some(day_after(legacy)));
                    changed.entry(DefectId::D1).or_default().insert(i64::from(row.id.get()));
                } else if is_sentinel {
                    prop_assert_eq!(written, None);
                    changed.entry(DefectId::D5).or_default().insert(i64::from(row.id.get()));
                } else {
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
    }
}
