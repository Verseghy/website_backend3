//! The pure part of the events step (docs/design/data-migration.md §6.9):
//! from a row of the legacy `events_data` to a row of `events`.
//!
//! `id`, `title`, `color` and the two audit instants, which Laravel wrote as
//! UTC wall time and the import reads as UTC (§5.2), are copied verbatim
//! (§5.3). Three values change:
//!
//! - **The start and the end.** `date_from` and `date_to` hold the
//!   Europe/Budapest wall time that an editor typed (ADR 0010, the table of
//!   its Context), and `events` stores instants (point 1). Each converts
//!   through `input::stored_wall_time`, the conversion of every event save,
//!   which goes through the one Budapest module (point 5) and keeps the
//!   seconds, such as the old date-time picker's `00:00:52` (public-api.md
//!   §4). A wall time that the autumn change repeats takes the earlier
//!   instant, summer time, `+02:00`; one that the spring change skips refuses
//!   the row on its field (point 6), a field rule of the target like a
//!   post's day without a midnight: `apply` stops at it, naming the table,
//!   the row and the field, and a dry run lists it and fails at its end
//!   (§4.2, ADR 0047 §2). The legacy data holds none (§5.2).
//! - **The description**: one that is empty or only white space becomes
//!   NULL, the one form of "no description" that backend3 stores (parity
//!   SHR-09), as the authors', posts' and colleagues' steps do. For events
//!   this is the maintainer's answer of 2026-12-18 (DECISIONS R60, D276).
//!
//! The copied values still have to meet the event rules of
//! [`crate::domain::events`], which every admin save meets, with the
//! differences that the specification makes for an imported row (§4.3):
//! nothing is trimmed, so the colour must be `#rrggbb` as it stands, and a
//! title or description over its length limit is imported and reported, not
//! refused ([`Exemption::LengthLimit`]). An end before the start is the
//! table's CHECK `events_ends_after_start` to refuse, compared as instants
//! as a save compares them, so the database names the rule (§4.2); no
//! legacy event has one (§6.9).
//!
//! **V11** (§10, [`super::times`]): every stored start and end, converted
//! back to Europe/Budapest, gives the legacy `DATETIME` to the second, and
//! the stored `created_at` and `updated_at` are the legacy instants.
//! [`LegacyEvent::expected_times`] gives the source's side of the check for
//! [`TIME_COLUMNS`], in their order.
//!
//! No message shows a stored value: a refusal names the field and its rule.

use std::num::NonZeroU32;

use chrono::{DateTime, NaiveDateTime, Utc};

use super::{
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail},
    tables::{ExemptedRow, TargetRule},
    times::SourceTime,
};
use crate::domain::{
    events::{
        COLOR_FIELD, DESCRIPTION_FIELD, DESCRIPTION_MAX_CHARS, ENDS_AT_FIELD, EventRevision,
        STARTS_AT_FIELD, TITLE_FIELD, TITLE_MAX_CHARS,
    },
    input::{self, FieldError, FieldRule},
};

/// The legacy table of the events.
pub const LEGACY_TABLE: &str = "events_data";

/// The columns of `events` that V11 compares with the source (§10), in the
/// order of [`LegacyEvent::expected_times`].
pub const TIME_COLUMNS: [&str; 4] = [STARTS_AT_FIELD, ENDS_AT_FIELD, "created_at", "updated_at"];

/// How V4 compares `events` ([`LegacyEvent::expected_cells`]). The rows are
/// listed in the report: the website's calendar shows every event.
pub const DIGESTS: DigestedTable = DigestedTable {
    table: "events",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(TITLE_FIELD),
        DigestColumn::transform(DESCRIPTION_FIELD),
        DigestColumn::source(COLOR_FIELD),
        DigestColumn::transform(STARTS_AT_FIELD),
        DigestColumn::transform(ENDS_AT_FIELD),
        DigestColumn::source("created_at"),
        DigestColumn::source("updated_at"),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `events_data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEvent {
    /// The event's id, which it keeps.
    pub id: NonZeroU32,
    /// The title, as stored.
    pub title: String,
    /// The description, as stored.
    pub description: Option<String>,
    /// The colour, as stored.
    pub color: String,
    /// The start, a Europe/Budapest wall time, as stored.
    pub date_from: NaiveDateTime,
    /// The end, a Europe/Budapest wall time, as stored.
    pub date_to: NaiveDateTime,
    /// When the event was created, a UTC instant (§5.2).
    pub created_at: DateTime<Utc>,
    /// When the event was last changed, a UTC instant (§5.2).
    pub updated_at: DateTime<Utc>,
}

impl LegacyEvent {
    /// Checks the event against the rules of an event save, as the module
    /// documentation says, and returns its imported state, which the row and
    /// its `import` revision hold (§5.4), with the rules it is exempted from.
    ///
    /// # Errors
    ///
    /// The [`TargetRule::Field`] of the first field that breaks a rule the
    /// import keeps, in the order of the event form: a title that is empty
    /// or only white space, a colour that is not `#rrggbb` as it stands, then
    /// a start and an end that the spring change skips
    /// ([`FieldRule::InvalidTime`]).
    pub fn import(&self) -> Result<(EventRevision, Vec<ExemptedRow>), TargetRule> {
        // No limits here: the lengths are only reported.
        input::required_text(TITLE_FIELD, &self.title, usize::MAX).map_err(TargetRule::Field)?;
        let description = self.description.as_deref();
        input::optional_text(DESCRIPTION_FIELD, description, usize::MAX)
            .map_err(TargetRule::Field)?;
        // Not trimmed: the CHECK `events_color_format` sees the stored value.
        if !input::is_color(&self.color) {
            return Err(TargetRule::Field(FieldError::new(
                COLOR_FIELD,
                FieldRule::InvalidColor,
            )));
        }
        let starts_at =
            input::stored_wall_time(STARTS_AT_FIELD, self.date_from).map_err(TargetRule::Field)?;
        let ends_at =
            input::stored_wall_time(ENDS_AT_FIELD, self.date_to).map_err(TargetRule::Field)?;

        let title = ExemptedRow::over_length(self.id, TITLE_FIELD, &self.title, TITLE_MAX_CHARS);
        let long_description = description.and_then(|text| {
            ExemptedRow::over_length(self.id, DESCRIPTION_FIELD, text, DESCRIPTION_MAX_CHARS)
        });
        let imported = EventRevision {
            title: self.title.clone(),
            description: description
                .filter(|text| !input::trim(text).is_empty())
                .map(ToOwned::to_owned),
            color: self.color.clone(),
            starts_at,
            ends_at,
        };
        Ok((
            imported,
            title.into_iter().chain(long_description).collect(),
        ))
    }

    /// What V4 expects the event's row to hold, in the order of [`DIGESTS`].
    ///
    /// - `imported`: what [`Self::import`] made of the row.
    #[must_use]
    pub fn expected_cells(&self, imported: &EventRevision) -> Vec<ExpectedCell> {
        let mut cells: Vec<ExpectedCell> = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::text(&self.title).into(),
            DigestValue::optional_text(imported.description.as_deref()).into(),
            DigestValue::text(&self.color).into(),
            DigestValue::Instant(imported.starts_at).into(),
            DigestValue::Instant(imported.ends_at).into(),
            DigestValue::Instant(self.created_at).into(),
            DigestValue::Instant(self.updated_at).into(),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }

    /// The source's side of V11 for this event, in the order of
    /// [`TIME_COLUMNS`]: the start and the end as the Budapest wall times
    /// that the legacy row holds, and the two audit instants.
    #[must_use]
    pub const fn expected_times(&self) -> [SourceTime; TIME_COLUMNS.len()] {
        [
            SourceTime::BudapestWall(self.date_from),
            SourceTime::BudapestWall(self.date_to),
            SourceTime::Instant(self.created_at),
            SourceTime::Instant(self.updated_at),
        ]
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike, NaiveDate, TimeDelta};
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        budapest,
        events::{EventInput, EventInputError},
        import_mysql::{digests::testing::row_by_column, tables::Exemption, values::RowKey},
    };

    fn wall(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("a test wall time")
    }

    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect("a test instant")
    }

    /// An event with the given times and plain other values.
    fn event(date_from: &str, date_to: &str) -> LegacyEvent {
        LegacyEvent {
            id: NonZeroU32::new(7).expect("an id"),
            title: "Évnyitó".to_owned(),
            description: None,
            color: "#1E88e5".to_owned(),
            date_from: wall(date_from),
            date_to: wall(date_to),
            created_at: instant("2019-01-16T08:30:00Z"),
            updated_at: instant("2019-02-01T10:00:59Z"),
        }
    }

    /// The imported start and end of `event`.
    fn times(event: &LegacyEvent) -> (DateTime<Utc>, DateTime<Utc>) {
        let (imported, _) = event.import().expect("imported");
        (imported.starts_at, imported.ends_at)
    }

    #[test]
    fn an_event_is_imported_verbatim_with_its_times_as_instants() {
        let mut legacy = event("2019-03-15 00:00:52", "2019-03-15 23:59:00");
        legacy.title = " Tavaszi  szünet ".to_owned();
        legacy.description = Some("Első sor\r\n &amp; második ".to_owned());
        assert_eq!(
            legacy.import(),
            Ok((
                EventRevision {
                    title: " Tavaszi  szünet ".to_owned(),
                    description: Some("Első sor\r\n &amp; második ".to_owned()),
                    color: "#1E88e5".to_owned(),
                    // Winter time, +01:00; the picker's seconds are kept.
                    starts_at: instant("2019-03-14T23:00:52Z"),
                    ends_at: instant("2019-03-15T22:59:00Z"),
                },
                Vec::new()
            ))
        );
    }

    #[test]
    fn the_fixtures_of_public_api_17_2_convert_with_their_seconds() {
        // public-api.md §17.2: summer, winter and the whole-day convention.
        for (from, to, starts_at, ends_at) in [
            (
                "2019-07-01 00:00:00",
                "2019-07-01 23:59:00",
                "2019-06-30T22:00:00Z",
                "2019-07-01T21:59:00Z",
            ),
            (
                "2019-12-01 00:01:00",
                "2019-12-01 23:59:59",
                "2019-11-30T23:01:00Z",
                "2019-12-01T22:59:59Z",
            ),
        ] {
            assert_eq!(
                times(&event(from, to)),
                (instant(starts_at), instant(ends_at)),
                "{from}"
            );
        }
    }

    #[test]
    fn half_past_eleven_at_night_is_21_30_utc_in_summer_and_22_30_in_winter() {
        // ADR 0010, "What must be true": the evening hour that a UTC reading
        // would move to the next day.
        assert_eq!(
            times(&event("2019-06-14 23:30:00", "2019-06-14 23:30:00")).0,
            instant("2019-06-14T21:30:00Z")
        );
        assert_eq!(
            times(&event("2019-01-14 23:30:00", "2019-01-14 23:30:00")).0,
            instant("2019-01-14T22:30:00Z")
        );
    }

    #[test]
    fn the_days_of_the_clock_changes_convert_by_point_6() {
        // The spring change day, 00:00 to 23:59: an hour shorter.
        assert_eq!(
            times(&event("2019-03-31 00:00:00", "2019-03-31 23:59:00")),
            (
                instant("2019-03-30T23:00:00Z"),
                instant("2019-03-31T21:59:00Z")
            )
        );
        // The repeated autumn hour takes its earlier instant, summer time.
        assert_eq!(
            times(&event("2019-10-27 02:30:00", "2019-10-27 02:30:15")),
            (
                instant("2019-10-27T00:30:00Z"),
                instant("2019-10-27T00:30:15Z")
            )
        );
    }

    #[test]
    fn a_time_that_the_spring_change_skips_refuses_the_row_on_its_field() {
        let refused = |field| {
            Err(TargetRule::Field(FieldError::new(
                field,
                FieldRule::InvalidTime,
            )))
        };
        assert_eq!(
            event("2019-03-31 02:30:00", "2019-03-31 04:00:00").import(),
            refused(STARTS_AT_FIELD)
        );
        assert_eq!(
            event("2019-03-31 01:59:59", "2019-03-31 02:00:00").import(),
            refused(ENDS_AT_FIELD)
        );
        // The start is checked first.
        assert_eq!(
            event("2019-03-31 02:00:00", "2019-03-31 02:59:59").import(),
            refused(STARTS_AT_FIELD)
        );
        // The report and the error name the field and its rule, never the
        // time.
        assert_eq!(
            TargetRule::Field(FieldError::new(STARTS_AT_FIELD, FieldRule::InvalidTime)).to_string(),
            "field rule: starts_at is a Europe/Budapest wall time that cannot be stored: one that \
             the clocks skip when summer time starts, or one that is not a whole second"
        );
    }

    #[test]
    fn an_end_before_the_start_is_left_to_the_tables_check() {
        // The database names `events_ends_after_start` (§4.2); the step
        // writes the instants as they convert.
        let (starts_at, ends_at) = times(&event("2019-05-02 10:00:00", "2019-05-02 09:59:59"));
        assert!(ends_at < starts_at);
        // In the repeated hour both take summer time, so the wall order is
        // the order of the instants.
        let (starts_at, ends_at) = times(&event("2019-10-27 02:45:00", "2019-10-27 02:15:00"));
        assert!(ends_at < starts_at);
    }

    #[test]
    fn an_empty_description_becomes_null() {
        for description in [None, Some(""), Some(" \r\n"), Some("\u{a0}\u{feff}")] {
            let mut legacy = event("2019-05-02 10:00:00", "2019-05-02 11:00:00");
            legacy.description = description.map(ToOwned::to_owned);
            let (imported, exempted) = legacy.import().expect("imported");
            assert_eq!(imported.description, None, "{description:?}");
            assert_eq!(exempted, Vec::new());
        }
    }

    #[test]
    fn a_blank_title_and_a_colour_off_the_pattern_are_refused() {
        let mut legacy = event("2019-05-02 10:00:00", "2019-05-02 11:00:00");
        for title in ["", " \u{a0}\n"] {
            legacy.title = title.to_owned();
            assert_eq!(
                legacy.import(),
                Err(TargetRule::Field(FieldError::new(
                    TITLE_FIELD,
                    FieldRule::Required
                ))),
                "{title:?}"
            );
        }
        legacy.title = "Évnyitó".to_owned();
        // A save would trim " #000000"; the import keeps what is stored.
        for color in [
            "#00000",
            "000000",
            " #000000",
            "#000000\n",
            "#00000g",
            "rgba(0,0,0,1)",
        ] {
            legacy.color = color.to_owned();
            assert_eq!(
                legacy.import(),
                Err(TargetRule::Field(FieldError::new(
                    COLOR_FIELD,
                    FieldRule::InvalidColor
                ))),
                "{color:?}"
            );
        }
    }

    #[test]
    fn texts_over_their_limits_are_exempted_and_counted() {
        let exempted = |field, chars, max| ExemptedRow {
            key: RowKey::id(7),
            field,
            exemption: Exemption::LengthLimit { chars, max },
        };
        let mut legacy = event("2019-05-02 10:00:00", "2019-05-02 11:00:00");
        legacy.title = "Ő".repeat(255);
        legacy.description = Some("ű".repeat(1024));
        assert_eq!(
            legacy.import().map(|(_, exempted)| exempted),
            Ok(Vec::new())
        );
        legacy.title.push('x');
        legacy.description = Some(format!("{}xy", "ű".repeat(1024)));
        assert_eq!(
            legacy.import().map(|(_, exempted)| exempted),
            Ok(vec![
                exempted(TITLE_FIELD, 256, 255),
                exempted(DESCRIPTION_FIELD, 1026, 1024),
            ])
        );
    }

    #[test]
    fn the_expected_times_are_the_legacy_values() {
        let legacy = event("2019-10-27 02:30:00", "2019-10-27 23:59:00");
        assert_eq!(
            legacy.expected_times(),
            [
                SourceTime::BudapestWall(wall("2019-10-27 02:30:00")),
                SourceTime::BudapestWall(wall("2019-10-27 23:59:00")),
                SourceTime::Instant(instant("2019-01-16T08:30:00Z")),
                SourceTime::Instant(instant("2019-02-01T10:00:59Z")),
            ]
        );
        // The imported instants give them back.
        let (imported, _) = legacy.import().expect("imported");
        let stored = [
            imported.starts_at,
            imported.ends_at,
            legacy.created_at,
            legacy.updated_at,
        ];
        for (expected, stored) in legacy.expected_times().into_iter().zip(stored) {
            assert!(expected.is_given_back_by(stored), "{expected:?}");
        }
    }

    /// The last Sunday of `month` in `year`, for March and October, the days
    /// on which Budapest's clocks change (at 02:00 and 03:00 local time).
    fn last_sunday(year: i32, month: u32) -> NaiveDate {
        let last = NaiveDate::from_ymd_opt(year, month, 31).expect("March and October have 31");
        last - TimeDelta::days(i64::from(last.weekday().num_days_from_sunday()))
    }

    /// A day from 2018 to 2030, the legacy years and the next ones: half of
    /// them any day, half of them a day on which the clocks change. A
    /// uniform day would be a clock-change day in about one draw of 180, so
    /// a run of 256 cases would seldom reach the spring gap or the repeated
    /// autumn hour.
    fn day() -> impl Strategy<Value = NaiveDate> {
        prop_oneof![
            (2018..=2030_i32, 1..=12_u32, 1..=31_u32)
                .prop_filter_map("a day of the month", |(year, month, day)| {
                    NaiveDate::from_ymd_opt(year, month, day)
                }),
            (2018..=2030_i32, prop_oneof![Just(3_u32), Just(10_u32)])
                .prop_map(|(year, month)| last_sunday(year, month)),
        ]
    }

    /// A wall time on a [`day`], to the second, with half of the hours from
    /// 01 to 03, around the clock changes: on a spring change day about one
    /// draw in five falls in the skipped hour.
    fn wall_time() -> impl Strategy<Value = NaiveDateTime> {
        (
            day(),
            prop_oneof![0..24_u32, 1..4_u32],
            0..60_u32,
            0..60_u32,
        )
            .prop_map(|(date, h, m, s)| date.and_hms_opt(h, m, s).expect("a time of day in range"))
    }

    #[test]
    fn the_last_sundays_are_the_clock_change_days() {
        assert_eq!(
            last_sunday(2019, 3),
            NaiveDate::from_ymd_opt(2019, 3, 31).expect("a day")
        );
        assert_eq!(
            last_sunday(2019, 10),
            NaiveDate::from_ymd_opt(2019, 10, 27).expect("a day")
        );
        assert_eq!(
            last_sunday(2026, 10),
            NaiveDate::from_ymd_opt(2026, 10, 25).expect("a day")
        );
        // The skipped hour of that spring day is refused.
        assert!(budapest::wall_to_instant(wall("2019-03-31 02:30:00")).is_err());
    }

    proptest! {
        /// ADR 0010 point 6: every wall time that exists converts to an
        /// instant that gives it back, seconds included, which is what V11
        /// checks; one that does not exist refuses the row.
        #[test]
        fn every_wall_time_that_exists_round_trips(from in wall_time(), to in wall_time()) {
            let mut legacy = event("2019-05-02 10:00:00", "2019-05-02 11:00:00");
            legacy.date_from = from;
            legacy.date_to = to;
            match (budapest::wall_to_instant(from), budapest::wall_to_instant(to)) {
                (Ok(starts_at), Ok(ends_at)) => {
                    let (imported, _) = legacy.import().expect("both exist");
                    prop_assert_eq!((imported.starts_at, imported.ends_at), (starts_at, ends_at));
                    for (expected, stored) in legacy.expected_times().into_iter().zip([
                        starts_at,
                        ends_at,
                        legacy.created_at,
                        legacy.updated_at,
                    ]) {
                        prop_assert!(expected.is_given_back_by(stored));
                    }
                }
                (Err(_), _) => prop_assert_eq!(
                    legacy.import(),
                    Err(TargetRule::Field(FieldError::new(STARTS_AT_FIELD, FieldRule::InvalidTime)))
                ),
                (Ok(_), Err(_)) => prop_assert_eq!(
                    legacy.import(),
                    Err(TargetRule::Field(FieldError::new(ENDS_AT_FIELD, FieldRule::InvalidTime)))
                ),
            }
        }

        /// The import refuses what an event save refuses, but for the
        /// length of an exempted text and an end before the start, which the
        /// table's CHECK refuses; what it stores is what a save would store,
        /// but for the trimming.
        #[test]
        fn the_import_keeps_the_rules_of_an_event_save(
            title in "[ a-zőű]{0,3}|[a-zőű]{250,260}",
            description in proptest::option::of("[ \\n]{0,3}|[ a-zőű]{0,5}|[a-zőű]{1020,1030}"),
            color in "#[0-9a-fA-F]{6}|#[0-9a-g]{5,6}|[ ]?#[0-9]{6}",
            from in wall_time(),
            to in wall_time(),
        ) {
            let mut legacy = event("2019-05-02 10:00:00", "2019-05-02 11:00:00");
            legacy.title = title.clone();
            legacy.description = description.clone();
            legacy.color = color.clone();
            legacy.date_from = from;
            legacy.date_to = to;
            let saved = EventInput::check(&title, description.as_deref(), &color, from, to);
            match legacy.import() {
                Ok((imported, exempted)) => match (saved, exempted.first()) {
                    (Ok(saved), None) => {
                        prop_assert_eq!(input::trim(&imported.title), saved.title());
                        prop_assert_eq!(
                            imported.description.as_deref().map(input::trim),
                            saved.description()
                        );
                        prop_assert_eq!(&imported.color, saved.color());
                        prop_assert_eq!(
                            (imported.starts_at, imported.ends_at),
                            (saved.starts_at(), saved.ends_at())
                        );
                    }
                    (Err(EventInputError::EndsBeforeStart), None) => {
                        prop_assert!(imported.ends_at < imported.starts_at);
                    }
                    (saved, Some(first)) => prop_assert_eq!(
                        saved.map(|_| ()),
                        Err(EventInputError::Field(FieldError::new(
                            first.field,
                            FieldRule::TooLong { max: if first.field == TITLE_FIELD {
                                TITLE_MAX_CHARS
                            } else {
                                DESCRIPTION_MAX_CHARS
                            } }
                        )))
                    ),
                    (Err(refused), None) => prop_assert!(false, "a save refuses it: {refused}"),
                },
                // A save trims the colour, so it may take one that the
                // import, which stores the colour as it stands, refuses.
                Err(TargetRule::Field(refused))
                    if refused.field == COLOR_FIELD && input::is_color(input::trim(&color)) =>
                {
                    prop_assert!(!input::is_color(&color));
                }
                Err(TargetRule::Field(refused)) => match saved {
                    // A save stops at an earlier field's length, which the
                    // import only reports.
                    Err(EventInputError::Field(FieldError {
                        rule: FieldRule::TooLong { .. },
                        ..
                    })) => {}
                    Err(EventInputError::Field(error)) => prop_assert_eq!(error, refused),
                    _ => prop_assert!(false, "a save accepts what the import refuses: {}", refused),
                },
                Err(other) => prop_assert!(false, "no field rule: {other}"),
            }
        }
    }

    #[test]
    fn v4_expects_the_instants_of_an_event_and_its_legacy_audit_times() {
        let mut legacy = event("2019-07-01 00:00:00", "2019-07-01 23:59:00");
        legacy.description = Some("Első sor\r\n".to_owned());
        let (imported, _) = legacy.import().expect("imported");
        let at = |text| DigestValue::Instant(instant(text)).into();
        assert_eq!(
            row_by_column(&DIGESTS, legacy.expected_cells(&imported)),
            [
                ("id", DigestValue::Integer(7).into()),
                ("title", DigestValue::text("Évnyitó").into()),
                ("description", DigestValue::text("Első sor\r\n").into()),
                ("color", DigestValue::text("#1E88e5").into()),
                ("starts_at", at("2019-06-30T22:00:00Z")),
                ("ends_at", at("2019-07-01T21:59:00Z")),
                ("created_at", at("2019-01-16T08:30:00Z")),
                ("updated_at", at("2019-02-01T10:00:59Z")),
            ]
        );
    }

    proptest! {
        // V4 and the revision hold the same texts and times, whatever the
        // event is.
        #[test]
        fn v4_expects_what_the_revision_of_an_event_records(
            title in "[^ ].{0,20}",
            description in proptest::option::of(any::<String>()),
            minutes in 0_i64..525_600,
        ) {
            let mut legacy = event("2019-01-01 00:00:00", "2019-01-01 00:00:00");
            legacy.title = title;
            legacy.description = description;
            legacy.date_from += TimeDelta::minutes(minutes);
            legacy.date_to = legacy.date_from + TimeDelta::days(1);
            let Ok((imported, _)) = legacy.import() else {
                return Err(TestCaseError::reject("a refused title or a skipped hour"));
            };
            let row = row_by_column(&DIGESTS, legacy.expected_cells(&imported));
            prop_assert_eq!(&row[1].1, &DigestValue::text(&legacy.title).into());
            prop_assert_eq!(
                &row[2].1,
                &DigestValue::optional_text(imported.description.as_deref()).into()
            );
            prop_assert_eq!(&row[4].1, &DigestValue::Instant(imported.starts_at).into());
            prop_assert_eq!(&row[5].1, &DigestValue::Instant(imported.ends_at).into());
        }
    }
}
