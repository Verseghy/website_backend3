//! What the read-only task `events_tz_report` prints: the Europe/Budapest
//! wall times of the events that are not over yet (ADR 0010, Consequences;
//! ADR 0041 §3 step 5).
//!
//! An event stores its start and end as instants, and an editor typed them
//! as Budapest wall times (ADR 0010). When the tz data changes Hungary's
//! rules, a stored instant stays where it is, but its wall time, which both
//! APIs show, moves. So for a PR that moves chrono-tz, the operator runs the
//! task under the old build and under the new one, diffs the two outputs,
//! and enters again every event whose line changed. Only the count of
//! changed events goes into the PR (ADR 0003). After go-live both runs are
//! on production, just before and right after the deploy (ADR 0118); the
//! documentation of `tasks::events_tz_report` has the whole procedure.
//!
//! That use decides the form:
//!
//! - **One line per event, by id**, the same in both runs, so that a plain
//!   `diff` of two reports shows exactly the events that moved: the id, the
//!   start and the end as `YYYY-MM-DD HH:MM:SS`
//!   ([`date_text::format_wall_time`], the API's form, seconds included),
//!   and `live` or `trashed`, separated by tabs. No title or description:
//!   the id is enough to find the event, and the output may end up in a
//!   pod's log.
//! - **Which events count as future ones** is the maintainer's answer
//!   of 2026-12-18 (DECISIONS R60, D275; ADR 0010 and ADR 0041 say only
//!   "future events"). The cut is a calendar day, the Budapest day of "now"
//!   ([`ReportCut::at`]): the report lists every event that ends at or
//!   after that day's midnight, ongoing ones included, so two runs on the
//!   same day list the same events, whatever the hour between them. A
//!   trashed event is listed too, marked: a restore brings back its stored
//!   instants.
//! - **Header lines start with `#`**: the cut, the tz data version of the
//!   build ([`budapest::TZ_DATA_VERSION`]), which tells the two outputs
//!   apart, and the column names; the last line counts the events. So every
//!   line of a report starts with `#` or with an event's id.
//! - **A run that did not read** (another run held the task lock) prints
//!   [`SKIPPED`] alone, a `#` line that says so, never an empty report,
//!   which a diff would read as every event gone.
//!
//! The conversion is the one of [`budapest`] (ADR 0010 point 5), the one
//! that the APIs use, so the report shows what an editor would see.

use std::fmt::Write as _;

use chrono::{DateTime, NaiveDate, Utc};

use super::{
    budapest::{self, BudapestTimeError},
    date_text,
};

/// What the report shows of a stored event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportedEvent {
    /// The event's id.
    pub id: i64,
    /// The stored start.
    pub starts_at: DateTime<Utc>,
    /// The stored end.
    pub ends_at: DateTime<Utc>,
    /// Whether the event is in the trash.
    pub trashed: bool,
}

/// From which instant the report lists events: the Budapest midnight of a
/// calendar day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportCut {
    /// The calendar day, in Budapest.
    pub day: NaiveDate,
    /// Its midnight, the earliest end that the report lists.
    pub from: DateTime<Utc>,
}

impl ReportCut {
    /// The cut of a run at `now`: the midnight of `now`'s Budapest day, the
    /// maintainer's reading of "future events" (2026-12-18, DECISIONS R60,
    /// D275; module documentation).
    ///
    /// - `now`: the instant of the run, from the caller's clock (ADR 0008
    ///   rule 1).
    ///
    /// # Errors
    ///
    /// The [`BudapestTimeError`] of a `now` at an end of chrono's range.
    /// Every day since 1984 has a Budapest midnight.
    pub fn at(now: DateTime<Utc>) -> Result<Self, BudapestTimeError> {
        let day = budapest::today(now)?;
        Ok(Self {
            day,
            from: budapest::date_to_midnight(day)?,
        })
    }
}

/// What a run prints in the place of the report when another run of the
/// task holds its lock (ADR 0016 §4), so that a saved output that is no
/// report says so.
pub const SKIPPED: &str = "# events_tz_report: skipped, because another run of the task holds \
                           its lock; this is no report, run the task again once that run has \
                           ended\n";

/// What a column shows for an instant that has no wall time in chrono's
/// range, which no save stores, so that one such row does not hide the rest.
const NO_WALL_TIME: &str = "(no wall time)";

/// The report: the header lines, one line per event in id order, and the
/// count, each line ended by a line feed.
///
/// - `cut`: the cut that chose the events, for the header.
/// - `events`: the events to list, in any order; the caller chose them by
///   the cut.
#[must_use]
pub fn render(cut: &ReportCut, events: &[ReportedEvent]) -> String {
    let mut sorted = events.to_vec();
    sorted.sort_by_key(|event| event.id);
    let mut report = format!(
        "# events_tz_report: the {zone} wall times of the events that end on or after {day} \
         00:00:00\n# tz data: {version}\n# id\tstarts_at\tends_at\tstate\n",
        zone = budapest::ZONE_NAME,
        day = cut.day,
        version = budapest::TZ_DATA_VERSION,
    );
    for event in &sorted {
        report.push_str(&event_line(event));
        report.push('\n');
    }
    let count = sorted.len();
    let noun = if count == 1 { "event" } else { "events" };
    // Writing into a `String` cannot fail.
    let _ = writeln!(report, "# {count} {noun}");
    report
}

/// One event's line, without its line feed.
fn event_line(event: &ReportedEvent) -> String {
    let wall = |instant| {
        budapest::instant_to_wall(instant)
            .map_or_else(|_| NO_WALL_TIME.to_owned(), date_text::format_wall_time)
    };
    let state = if event.trashed { "trashed" } else { "live" };
    format!(
        "{}\t{}\t{}\t{state}",
        event.id,
        wall(event.starts_at),
        wall(event.ends_at)
    )
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDateTime, TimeDelta};
    use proptest::prelude::*;

    use super::*;

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("a test instant")
    }

    fn event(id: i64, starts_at: &str, ends_at: &str, trashed: bool) -> ReportedEvent {
        ReportedEvent {
            id,
            starts_at: instant(starts_at),
            ends_at: instant(ends_at),
            trashed,
        }
    }

    #[test]
    fn the_cut_is_the_budapest_midnight_of_the_runs_day() {
        let cut = |now| ReportCut::at(instant(now)).expect("a cut");
        // 23:30 UTC in winter is already the next day in Budapest.
        assert_eq!(
            cut("2026-12-17T23:30:00Z"),
            ReportCut {
                day: NaiveDate::from_ymd_opt(2026, 12, 18).expect("a day"),
                from: instant("2026-12-17T23:00:00Z"),
            }
        );
        // In summer the midnight is 22:00 UTC; every hour of the day gives it.
        for now in ["2026-07-01T22:00:00Z", "2026-07-02T21:59:59Z"] {
            assert_eq!(
                cut(now),
                ReportCut {
                    day: NaiveDate::from_ymd_opt(2026, 7, 2).expect("a day"),
                    from: instant("2026-07-01T22:00:00Z"),
                },
                "{now}"
            );
        }
        assert!(ReportCut::at(DateTime::<Utc>::MAX_UTC).is_err());
    }

    #[test]
    fn the_report_lists_the_wall_times_by_id_with_the_header_and_the_count() {
        let cut = ReportCut::at(instant("2026-12-18T09:00:00Z")).expect("a cut");
        let events = [
            // In summer time, its seconds kept.
            event(12, "2027-06-14T21:30:00Z", "2027-06-14T21:59:52Z", false),
            // The repeated autumn hour, in summer time and in winter time.
            event(3, "2027-10-31T00:30:00Z", "2027-10-31T01:30:00Z", true),
            // Started before the cut, not over yet.
            event(7, "2026-12-01T07:00:00Z", "2026-12-21T22:59:00Z", false),
        ];
        // The tz data version is the build's, which a chrono-tz bump moves
        // (ADR 0041 §3 step 1); the rest of the form does not depend on it.
        assert_eq!(
            render(&cut, &events),
            format!(
                "# events_tz_report: the Europe/Budapest wall times of the events that end on \
                 or after 2026-12-18 00:00:00\n\
                 # tz data: {}\n\
                 # id\tstarts_at\tends_at\tstate\n\
                 3\t2027-10-31 02:30:00\t2027-10-31 02:30:00\ttrashed\n\
                 7\t2026-12-01 08:00:00\t2026-12-21 23:59:00\tlive\n\
                 12\t2027-06-14 23:30:00\t2027-06-14 23:59:52\tlive\n\
                 # 3 events\n",
                budapest::TZ_DATA_VERSION
            )
        );
    }

    #[test]
    fn the_skipped_line_is_one_header_line_that_no_report_has() {
        assert!(SKIPPED.starts_with("# events_tz_report: skipped"));
        assert!(SKIPPED.ends_with('\n'));
        assert_eq!(SKIPPED.lines().count(), 1);
        let cut = ReportCut::at(instant("2026-12-18T09:00:00Z")).expect("a cut");
        assert!(!render(&cut, &[]).contains(SKIPPED.trim_end()));
    }

    #[test]
    fn an_empty_report_has_its_header_and_count_and_one_event_is_singular() {
        let cut = ReportCut::at(instant("2026-12-18T09:00:00Z")).expect("a cut");
        let empty = render(&cut, &[]);
        assert!(
            empty.ends_with("# id\tstarts_at\tends_at\tstate\n# 0 events\n"),
            "{empty}"
        );
        let one = render(
            &cut,
            &[event(
                1,
                "2027-01-01T08:00:00Z",
                "2027-01-01T09:00:00Z",
                false,
            )],
        );
        assert!(one.ends_with("\n1\t2027-01-01 09:00:00\t2027-01-01 10:00:00\tlive\n# 1 event\n"));
    }

    #[test]
    fn an_instant_without_a_wall_time_is_marked_and_the_rest_listed() {
        let cut = ReportCut::at(instant("2026-12-18T09:00:00Z")).expect("a cut");
        let report = render(
            &cut,
            &[ReportedEvent {
                id: 4,
                starts_at: instant("2027-01-01T08:00:00Z"),
                ends_at: DateTime::<Utc>::MAX_UTC,
                trashed: false,
            }],
        );
        assert!(
            report.contains("\n4\t2027-01-01 09:00:00\t(no wall time)\tlive\n# 1 event\n"),
            "{report}"
        );
    }

    /// An instant from 1990 to 2100, to the second.
    fn stored_instant() -> impl Strategy<Value = DateTime<Utc>> {
        (631_152_000_i64..4_102_444_800)
            .prop_map(|seconds| DateTime::from_timestamp(seconds, 0).expect("in range"))
    }

    fn reported_event() -> impl Strategy<Value = ReportedEvent> {
        (
            1..10_000_i64,
            stored_instant(),
            0..1_000_000_i64,
            any::<bool>(),
        )
            .prop_map(|(id, starts_at, length, trashed)| ReportedEvent {
                id,
                starts_at,
                ends_at: starts_at + TimeDelta::seconds(length),
                trashed,
            })
    }

    proptest! {
        /// Whatever the order of the events, the report has three header
        /// lines, one line per event in id order whose wall times convert
        /// back to the stored instants (the earlier one in the repeated
        /// autumn hour, which is the only other instant they may give), and
        /// the count.
        #[test]
        fn every_event_has_one_line_whose_wall_times_give_back_its_instants(
            events in proptest::collection::vec(reported_event(), 0..20),
            now in stored_instant(),
        ) {
            let cut = ReportCut::at(now).expect("a cut");
            let report = render(&cut, &events);
            let lines: Vec<&str> = report.lines().collect();
            prop_assert_eq!(lines.len(), events.len() + 4);
            prop_assert!(lines[..3].iter().all(|line| line.starts_with('#')));
            prop_assert!(report.ends_with('\n'));
            let expected_count = format!("# {} event", events.len());
            prop_assert!(lines[lines.len() - 1].starts_with(&expected_count));

            let mut sorted = events.clone();
            sorted.sort_by_key(|event| event.id);
            for (line, event) in lines[3..lines.len() - 1].iter().zip(&sorted) {
                let cells: Vec<&str> = line.split('\t').collect();
                prop_assert_eq!(cells.len(), 4);
                prop_assert_eq!(cells[0], event.id.to_string());
                prop_assert_eq!(cells[3], if event.trashed { "trashed" } else { "live" });
                for (cell, stored) in [(cells[1], event.starts_at), (cells[2], event.ends_at)] {
                    let wall = NaiveDateTime::parse_from_str(cell, "%Y-%m-%d %H:%M:%S")
                        .expect("a wall time");
                    let back = budapest::wall_to_instant(wall).expect("it exists");
                    prop_assert!(
                        back == stored || back + TimeDelta::hours(1) == stored,
                        "{} for {}", cell, stored
                    );
                }
            }
        }

        /// The cut is a Budapest midnight on `now`'s Budapest day, at most a
        /// day before `now`.
        #[test]
        fn the_cut_is_the_last_budapest_midnight(now in stored_instant()) {
            let cut = ReportCut::at(now).expect("a cut");
            prop_assert!(budapest::is_budapest_midnight(cut.from));
            prop_assert_eq!(budapest::today(cut.from), Ok(cut.day));
            prop_assert_eq!(budapest::today(now), Ok(cut.day));
            prop_assert!(cut.from <= now && now - cut.from < TimeDelta::hours(25));
        }
    }
}
