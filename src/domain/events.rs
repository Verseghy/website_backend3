//! The pure rules of the school calendar's events, „események” (parity
//! EVT-01 to EVT-03; ADR 0009, ADR 0010, ADR 0011 §4, ADR 0020).
//!
//! - The list contract of `GET /api/admin/events` ([`LIST`]): the fields a
//!   list of events may be sorted on and the filters it takes.
//! - The fields of an event save ([`EventInput::check`], EVT-02): a title
//!   of 1 to [`TITLE_MAX_CHARS`] characters, an optional description of at
//!   most [`DESCRIPTION_MAX_CHARS`], a colour `#rrggbb`, and the start and
//!   the end as Europe/Budapest wall times (EVT-03), each checked with the
//!   shared input rules of `super::input` (SHR-09, SHR-13), and an end that
//!   is not before the start ([`EventInputError::EndsBeforeStart`]). Every
//!   rule of the `events` table is checked here, its two CHECKs and the
//!   whole seconds of its times included, so a value that the database would
//!   refuse is a field error first, never a server error.
//! - The revision snapshot of an event ([`EventRevision`], version 1), which
//!   every create and update writes (ADR 0011 §4) and the legacy import's
//!   `import` revisions will use too.
//!
//! An event's start and end are stored as instants and go on the wire as
//! Europe/Budapest wall times (ADR 0010; `dtos::shared::EventWallTime`). A
//! save converts each wall time to its instant with
//! `super::input::stored_wall_time`, through `super::budapest`: a wall time
//! that the spring change skips is refused on its field, and one of the
//! repeated autumn hour takes its first instant, summer time (ADR 0010
//! point 6). The end is compared with the start as instants, as the
//! table's CHECK compares them. Since both convert by the same rule, the
//! order of two typed wall times is the order of their instants, so an editor
//! never sees an end refused that reads later than its start.
//!
//! The list sorts them by the stored instant, never by the wall time: in the
//! repeated autumn hour the two orders differ (02:45 summer time comes before
//! 02:15 winter time), and only the instant is the order in which the events
//! happen.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};

use super::{
    input::{self, FieldError},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    revision::RevisionSnapshot,
};

/// The title field of an event save, as the request DTO and the revision
/// snapshot spell it (`dtos::admin::events::EventRequest`), and the column it
/// is stored in.
pub const TITLE_FIELD: &str = "title";

/// The description field of an event save, as the request DTO and the
/// revision snapshot spell it, and the column it is stored in.
pub const DESCRIPTION_FIELD: &str = "description";

/// The colour field of an event save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const COLOR_FIELD: &str = "color";

/// The start field of an event save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const STARTS_AT_FIELD: &str = "starts_at";

/// The end field of an event save, as the request DTO and the revision
/// snapshot spell it, and the column it is stored in.
pub const ENDS_AT_FIELD: &str = "ends_at";

/// The most characters an event's title has, once trimmed: the limit of the
/// old admin (parity EVT-02; ADR 0009, "Column types": the length limit
/// lives in domain validation, not in the schema).
pub const TITLE_MAX_CHARS: usize = 255;

/// The most characters an event's description has, once trimmed. The old
/// admin set none, and its column held 191, so every legacy description fits
/// (data-migration.md §6.9). This is the limit of the other short plain-text
/// descriptions, a post's and an author's (parity POS-F01, AUT-02).
pub const DESCRIPTION_MAX_CHARS: usize = 1024;

/// Why an event save was refused before the database was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum EventInputError {
    /// A field broke one of the rules that every resource shares.
    #[error(transparent)]
    Field(#[from] FieldError),
    /// The end is before the start (parity EVT-02), compared as instants as
    /// the table's CHECK `events_ends_after_start` compares them. An event
    /// may end at the instant it starts. A code of its own
    /// (`event.ends_before_start`), on the end's field: only events have it.
    #[error("{ENDS_AT_FIELD} is before {STARTS_AT_FIELD}: an event cannot end before it starts")]
    EndsBeforeStart,
}

/// The fields of an event save, checked and trimmed, with the start and the
/// end as the instants to store: what a create or an update writes, and
/// nothing else (parity SHR-10).
///
/// The only way to build one is [`EventInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EventInput {
    /// The trimmed title, 1 to [`TITLE_MAX_CHARS`] characters, without
    /// U+0000.
    title: String,
    /// The trimmed description, 1 to [`DESCRIPTION_MAX_CHARS`] characters,
    /// without U+0000; `None` for no description, never `Some("")`.
    description: Option<String>,
    /// The trimmed colour, `#rrggbb`, kept as written.
    color: String,
    /// The instant of the start, in whole seconds.
    starts_at: DateTime<Utc>,
    /// The instant of the end, in whole seconds, never before the start.
    ends_at: DateTime<Utc>,
}

impl EventInput {
    /// Checks the fields of an event save, in the order the event form shows
    /// them (the title, the description, the colour, the start, the end),
    /// and returns the values to store.
    ///
    /// - `title`: the title as the request sent it.
    /// - `description`: the description as the request sent it; `None` when
    ///   it sent `null` or left the member out.
    /// - `color`: the colour as the request sent it.
    /// - `starts_at`: the start, a Europe/Budapest wall time, the
    ///   `EventWallTime::wall` of the request's member.
    /// - `ends_at`: the end, the same way.
    ///
    /// The texts are trimmed, and the description keeps its line breaks. A
    /// description that is empty once trimmed is none (SHR-09). A whole-day
    /// event is entered as 00:00 to 23:59 of its days (parity EVT-03), which
    /// needs no rule of its own.
    ///
    /// # Errors
    ///
    /// The [`EventInputError`] of the first field that breaks a rule: the
    /// title (`super::input::required_text`, [`TITLE_MAX_CHARS`]), the
    /// description (`super::input::optional_text`,
    /// [`DESCRIPTION_MAX_CHARS`]), the colour (`super::input::color`), the
    /// start and then the end (`super::input::stored_wall_time`: a time that
    /// the spring change skips), and last [`EventInputError::EndsBeforeStart`]
    /// on the end.
    pub fn check(
        title: &str,
        description: Option<&str>,
        color: &str,
        starts_at: NaiveDateTime,
        ends_at: NaiveDateTime,
    ) -> Result<Self, EventInputError> {
        let title = input::required_text(TITLE_FIELD, title, TITLE_MAX_CHARS)?;
        let description =
            input::optional_text(DESCRIPTION_FIELD, description, DESCRIPTION_MAX_CHARS)?;
        let color = input::color(COLOR_FIELD, color)?;
        let starts_at = input::stored_wall_time(STARTS_AT_FIELD, starts_at)?;
        let ends_at = input::stored_wall_time(ENDS_AT_FIELD, ends_at)?;
        if ends_at < starts_at {
            return Err(EventInputError::EndsBeforeStart);
        }
        Ok(Self {
            title,
            description,
            color,
            starts_at,
            ends_at,
        })
    }

    /// The checked title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The checked description, `None` (stored as NULL) for none.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// The checked colour.
    #[must_use]
    pub fn color(&self) -> &str {
        &self.color
    }

    /// The instant of the start, as `events.starts_at` stores it.
    #[must_use]
    pub const fn starts_at(&self) -> DateTime<Utc> {
        self.starts_at
    }

    /// The instant of the end, as `events.ends_at` stores it; never before
    /// [`Self::starts_at`].
    #[must_use]
    pub const fn ends_at(&self) -> DateTime<Utc> {
        self.ends_at
    }
}

/// The revision snapshot of an event (ADR 0011 §4): its editable fields as
/// stored after the save.
///
/// Version 1. An event has no relation, and its audit columns are the
/// revision's own `created_at` and `created_by`, so they stay out. The start
/// and the end are the stored instants, as the columns hold them (serde
/// writes each as an RFC 3339 text in UTC), never the wall time of the
/// request: the revision is the record as the database holds it, built from
/// the stored row (`models::events::Model::revision_snapshot`). The history
/// sends them as the Budapest wall times that the record route sends
/// ([`RevisionSnapshot::WALL_TIME_FIELDS`]), so that a revert loads what the
/// form's inputs hold. The legacy import will write its `import` revisions
/// with this type too.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EventRevision {
    /// The event's title.
    pub title: String,
    /// The event's description, or `None` for none.
    pub description: Option<String>,
    /// The event's colour, `#rrggbb`.
    pub color: String,
    /// The instant at which the event starts.
    pub starts_at: DateTime<Utc>,
    /// The instant at which the event ends.
    pub ends_at: DateTime<Utc>,
}

impl RevisionSnapshot for EventRevision {
    const ENTITY_TYPE: &'static str = "events";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[
        TITLE_FIELD,
        DESCRIPTION_FIELD,
        COLOR_FIELD,
        STARTS_AT_FIELD,
        ENDS_AT_FIELD,
    ];
    const WALL_TIME_FIELDS: &'static [&'static str] = &[STARTS_AT_FIELD, ENDS_AT_FIELD];
}

/// What the admin list of events accepts (the shared list contract of
/// `super::list_query`).
///
/// - Sort fields: `title` and `description`, text in the Hungarian alphabet
///   (ADR 0020 §4); `starts_at` and `ends_at`, by the stored instant; and
///   `id`, which ra-core sorts on when a screen sets no sort of its own. A
///   list shows an event's title, description, start and end (EVT-01), so
///   each has a sortable header (SHR-03); the colour is not shown, so it is
///   not sortable. Events without a description come last in an ascending
///   sort on it and first in a descending one, PostgreSQL's order for NULL.
/// - Default order: by start, the latest first (EVT-01, "ordered by start,
///   descending"), then by id descending (SHR-03), so of two events that
///   start at the same instant the one created later comes first.
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   title and the description, the text columns that the list shows
///   (EVT-01, "search"; ADR 0020 §3; SHR-04); and `trashed`, the events in
///   the trash instead of the live ones (ADR 0011 §8), with the same sorts
///   and search.
///
/// The field names are those of the event DTO
/// (`dtos::admin::events::EventResponse`), because ra-core sorts on a
/// record's fields, and each is also the column's name.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("title", "title"),
        SortKey::text("description", "description"),
        SortKey::plain("starts_at", "starts_at"),
        SortKey::plain("ends_at", "ends_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "starts_at",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["title", "description"]),
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        budapest,
        input::FieldRule,
        list_query::{Collation, FilterValue, ListQueryError, OrderTerm, TIE_BREAK, parse},
        revision::check_snapshot_type,
    };

    /// Every field of [`LIST`] that a header may sort on.
    const SORTABLE: [&str; 5] = ["title", "description", "starts_at", "ends_at", "id"];

    /// A wall time of the tests, written `YYYY-MM-DD HH:MM:SS`.
    fn wall(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect(text)
    }

    /// An instant of the tests, written in RFC 3339.
    fn instant(text: &str) -> DateTime<Utc> {
        text.parse().expect(text)
    }

    /// Checks an event that differs from a valid one only in its times.
    fn times(starts_at: &str, ends_at: &str) -> Result<EventInput, EventInputError> {
        EventInput::check(
            "Tanévnyitó",
            None,
            "#1E88E5",
            wall(starts_at),
            wall(ends_at),
        )
    }

    /// The refusal of `field` for `rule`.
    fn refused(field: &'static str, rule: FieldRule) -> EventInputError {
        EventInputError::Field(FieldError::new(field, rule))
    }

    #[test]
    fn an_event_is_stored_trimmed_with_the_instants_of_its_wall_times() {
        let input = EventInput::check(
            "  Tanévnyitó ünnepség \u{feff}",
            Some("\n A tornateremben.\nUtána osztályfőnöki óra. "),
            " #1e88E5 ",
            wall("2026-09-01 08:00:00"),
            wall("2026-09-01 09:30:00"),
        )
        .expect("valid");
        assert_eq!(input.title(), "Tanévnyitó ünnepség");
        assert_eq!(
            input.description(),
            Some("A tornateremben.\nUtána osztályfőnöki óra.")
        );
        assert_eq!(input.color(), "#1e88E5");
        // Summer time, `+02:00`.
        assert_eq!(input.starts_at(), instant("2026-09-01T06:00:00Z"));
        assert_eq!(input.ends_at(), instant("2026-09-01T07:30:00Z"));
        // An empty description is none.
        for description in [None, Some(""), Some(" \t\n\u{a0}")] {
            let input = EventInput::check(
                "Szünet",
                description,
                "#000000",
                wall("2026-12-21 00:00:00"),
                wall("2027-01-03 23:59:00"),
            )
            .expect("valid");
            assert_eq!(input.description(), None, "{description:?}");
        }
    }

    #[test]
    fn summer_and_winter_times_convert_with_their_own_offsets() {
        for (starts_at, ends_at, start, end) in [
            // Summer time, `+02:00`, and a whole-day event, 00:00 to 23:59.
            (
                "2026-07-01 00:00:00",
                "2026-07-01 23:59:00",
                "2026-06-30T22:00:00Z",
                "2026-07-01T21:59:00Z",
            ),
            // Winter time, `+01:00`.
            (
                "2026-12-01 00:00:00",
                "2026-12-01 23:59:00",
                "2026-11-30T23:00:00Z",
                "2026-12-01T22:59:00Z",
            ),
            // Across the autumn change: summer time to winter time.
            (
                "2026-10-24 18:00:00",
                "2026-10-25 18:00:00",
                "2026-10-24T16:00:00Z",
                "2026-10-25T17:00:00Z",
            ),
            // The repeated autumn hour takes its first instant, summer time.
            (
                "2026-10-25 02:30:00",
                "2026-10-25 03:00:00",
                "2026-10-25T00:30:00Z",
                "2026-10-25T02:00:00Z",
            ),
            // A legacy picker second stays (ADR 0010, "Context").
            (
                "2026-09-01 00:00:52",
                "2026-09-01 23:59:52",
                "2026-08-31T22:00:52Z",
                "2026-09-01T21:59:52Z",
            ),
        ] {
            let input = times(starts_at, ends_at).expect(starts_at);
            assert_eq!(input.starts_at(), instant(start), "{starts_at}");
            assert_eq!(input.ends_at(), instant(end), "{ends_at}");
        }
    }

    #[test]
    fn a_time_that_the_spring_change_skips_is_refused_on_its_field() {
        assert_eq!(
            times("2026-03-29 02:30:00", "2026-03-29 04:00:00"),
            Err(refused(STARTS_AT_FIELD, FieldRule::InvalidTime))
        );
        assert_eq!(
            times("2026-03-29 01:00:00", "2026-03-29 02:00:00"),
            Err(refused(ENDS_AT_FIELD, FieldRule::InvalidTime))
        );
        // The start is checked first.
        assert_eq!(
            times("2026-03-29 02:59:59", "2026-03-29 02:00:00"),
            Err(refused(STARTS_AT_FIELD, FieldRule::InvalidTime))
        );
        // The seconds around the gap are kept.
        let input = times("2026-03-29 01:59:59", "2026-03-29 03:00:00").expect("valid");
        assert_eq!(input.starts_at(), instant("2026-03-29T00:59:59Z"));
        assert_eq!(input.ends_at(), instant("2026-03-29T01:00:00Z"));
    }

    #[test]
    fn an_end_before_the_start_is_refused_and_an_end_at_the_start_is_not() {
        assert_eq!(
            times("2026-09-01 08:00:00", "2026-09-01 07:59:59"),
            Err(EventInputError::EndsBeforeStart)
        );
        assert_eq!(
            times("2026-09-02 00:00:00", "2026-09-01 23:59:00"),
            Err(EventInputError::EndsBeforeStart)
        );
        // In the repeated autumn hour both times are summer time, so an end
        // that reads earlier is earlier.
        assert_eq!(
            times("2026-10-25 02:45:00", "2026-10-25 02:15:00"),
            Err(EventInputError::EndsBeforeStart)
        );
        let instant_event = times("2026-09-01 08:00:00", "2026-09-01 08:00:00").expect("valid");
        assert_eq!(instant_event.starts_at(), instant_event.ends_at());
        assert_eq!(
            EventInputError::EndsBeforeStart.to_string(),
            "ends_at is before starts_at: an event cannot end before it starts"
        );
    }

    #[test]
    fn the_text_fields_follow_the_shared_rules_at_their_limits() {
        let check = |title: &str, description: Option<&str>, color: &str| {
            EventInput::check(
                title,
                description,
                color,
                wall("2026-09-01 08:00:00"),
                wall("2026-09-01 09:00:00"),
            )
        };
        let title = "é".repeat(TITLE_MAX_CHARS);
        let description = "ő".repeat(DESCRIPTION_MAX_CHARS);
        let input = check(&title, Some(&description), "#ABCDEF").expect("at the limits");
        assert_eq!(input.title(), title);
        assert_eq!(input.description(), Some(description.as_str()));
        for (title, description, color, error) in [
            (
                "",
                None,
                "#ABCDEF",
                refused(TITLE_FIELD, FieldRule::Required),
            ),
            (
                " \u{3000} ",
                None,
                "#ABCDEF",
                refused(TITLE_FIELD, FieldRule::Required),
            ),
            (
                &"é".repeat(TITLE_MAX_CHARS + 1),
                None,
                "#ABCDEF",
                refused(TITLE_FIELD, FieldRule::TooLong { max: 255 }),
            ),
            (
                "Tanév\0nyitó",
                None,
                "#ABCDEF",
                refused(TITLE_FIELD, FieldRule::InvalidCharacter),
            ),
            (
                "Tanévnyitó",
                Some(&*"ő".repeat(DESCRIPTION_MAX_CHARS + 1)),
                "#ABCDEF",
                refused(DESCRIPTION_FIELD, FieldRule::TooLong { max: 1024 }),
            ),
            (
                "Tanévnyitó",
                Some("a\0b"),
                "#ABCDEF",
                refused(DESCRIPTION_FIELD, FieldRule::InvalidCharacter),
            ),
            (
                "Tanévnyitó",
                None,
                "",
                refused(COLOR_FIELD, FieldRule::Required),
            ),
            (
                "Tanévnyitó",
                None,
                "kék",
                refused(COLOR_FIELD, FieldRule::InvalidColor),
            ),
            (
                "Tanévnyitó",
                None,
                "#ABCDEFF",
                refused(COLOR_FIELD, FieldRule::InvalidColor),
            ),
            // The first refused field in the form's order: the title.
            (
                "",
                Some(&*"ő".repeat(1025)),
                "kék",
                refused(TITLE_FIELD, FieldRule::Required),
            ),
        ] {
            assert_eq!(check(title, description, color), Err(error), "{title:?}");
        }
        // The texts come before the times.
        assert_eq!(
            EventInput::check(
                "",
                None,
                "#ABCDEF",
                wall("2026-03-29 02:30:00"),
                wall("2026-03-29 01:00:00"),
            ),
            Err(refused(TITLE_FIELD, FieldRule::Required))
        );
    }

    #[test]
    fn the_revision_lists_every_editable_field_with_the_stored_instants() {
        assert_eq!(check_snapshot_type::<EventRevision>(), Ok(()));
        let revision = EventRevision {
            title: "Tanévnyitó".to_owned(),
            description: None,
            color: "#1E88E5".to_owned(),
            starts_at: instant("2026-09-01T06:00:00Z"),
            ends_at: instant("2026-09-01T07:30:00Z"),
        };
        let json = serde_json::to_value(&revision).expect("serializes");
        assert_eq!(
            json,
            serde_json::json!({
                "title": "Tanévnyitó",
                "description": null,
                "color": "#1E88E5",
                "starts_at": "2026-09-01T06:00:00Z",
                "ends_at": "2026-09-01T07:30:00Z",
            })
        );
        let keys: Vec<&str> = json
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut fields = EventRevision::FIELDS.to_vec();
        fields.sort_unstable();
        assert_eq!(keys, fields);
        assert_eq!(
            serde_json::from_value::<EventRevision>(json).expect("reads back"),
            revision
        );
        // The history sends the two times as wall times.
        assert_eq!(EventRevision::WALL_TIME_FIELDS, ["starts_at", "ends_at"]);
    }

    #[test]
    fn the_event_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn events_are_listed_by_start_latest_first_then_by_id_descending() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!((query.page, query.per_page), (1, 25));
        assert_eq!(
            query.order(),
            [
                OrderTerm {
                    column: "starts_at",
                    collation: Collation::Default,
                    direction: Direction::Desc,
                },
                TIE_BREAK,
            ]
        );
        // A header click on the start without a direction is ascending, as
        // ra-core never sends one: the tie-break stays descending (D157).
        let ascending = parse(&LIST, Some("sort=starts_at")).expect("by start");
        assert_eq!(ascending.direction, Direction::Asc);
        assert_eq!(ascending.order().last(), Some(&TIE_BREAK));
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, collation) in [
            ("title", Collation::Hungarian),
            ("description", Collation::Hungarian),
            ("starts_at", Collation::Default),
            ("ends_at", Collation::Default),
            ("id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}&order=ASC"))).expect(field);
            assert_eq!(query.sort.column, field);
            assert_eq!(query.sort.collation, collation);
            assert_eq!(query.direction, Direction::Asc);
        }
        // The colour is not shown, the audit columns neither, and ra-core's
        // camel case is not the DTO's name.
        for field in [
            "color",
            "created_at",
            "deleted_at",
            "startsAt",
            "start",
            "Title",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_list_reads_events_by_id_searches_them_and_lists_the_trash() {
        let query = parse(&LIST, Some("id=4&id=2")).expect("getMany");
        assert_eq!(query.filters.len(), 1);
        assert_eq!(query.filters[0].key.kind.columns(), ["id"]);
        assert_eq!(
            query.filters[0].value,
            FilterValue::Ids(BTreeSet::from([2, 4]))
        );
        let searched = parse(&LIST, Some("q=tanevnyito")).expect("the search box");
        assert_eq!(searched.filters.len(), 1);
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["title", "description"]
        );
        assert!(!query.in_trash() && !searched.in_trash());
        // The trash filter (ADR 0011 §8) takes the search and the sorts of
        // the live list.
        let trashed =
            parse(&LIST, Some("trashed=true&q=tanevnyito&sort=title")).expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.sort.column, "title");
        for value in ["false", "", "1"] {
            assert!(
                parse(&LIST, Some(&format!("trashed={value}"))).is_err(),
                "trashed={value}"
            );
        }
        // The list has no filter by colour or by month: the public calendar
        // has the months.
        for param in [
            "title",
            "color",
            "starts_at",
            "month",
            "deleted",
            "deleted_at",
        ] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=x"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    proptest! {
        #[test]
        fn a_save_is_refused_exactly_when_a_time_is_skipped_or_the_end_comes_first(
            // Wall times within a day of the 2026 spring and autumn changes.
            spring in any::<bool>(),
            start in 0u32..2 * 86_400,
            end in 0u32..2 * 86_400,
        ) {
            let day = if spring { "2026-03-28 12:00:00" } else { "2026-10-24 12:00:00" };
            let starts_at = wall(day) + chrono::Duration::seconds(i64::from(start));
            let ends_at = wall(day) + chrono::Duration::seconds(i64::from(end));
            let outcome = EventInput::check("Próba", None, "#123456", starts_at, ends_at);
            let start_instant = budapest::wall_to_instant(starts_at);
            let end_instant = budapest::wall_to_instant(ends_at);
            match (start_instant, end_instant) {
                (Err(_), _) => prop_assert_eq!(
                    outcome,
                    Err(refused(STARTS_AT_FIELD, FieldRule::InvalidTime))
                ),
                (Ok(_), Err(_)) => prop_assert_eq!(
                    outcome,
                    Err(refused(ENDS_AT_FIELD, FieldRule::InvalidTime))
                ),
                (Ok(first), Ok(last)) => {
                    // The instants keep the order of the typed wall times,
                    // the repeated autumn hour included.
                    prop_assert_eq!(first.cmp(&last), starts_at.cmp(&ends_at));
                    if last < first {
                        prop_assert_eq!(outcome, Err(EventInputError::EndsBeforeStart));
                    } else {
                        let input = outcome.expect("valid");
                        prop_assert_eq!((input.starts_at(), input.ends_at()), (first, last));
                        // Each converts back to the wall time that was typed.
                        prop_assert_eq!(budapest::instant_to_wall(first), Ok(starts_at));
                        prop_assert_eq!(budapest::instant_to_wall(last), Ok(ends_at));
                    }
                }
            }
        }

        #[test]
        fn a_save_keeps_the_texts_that_the_shared_rules_keep(
            title in any::<String>(),
            description in proptest::option::of(any::<String>()),
            color in "( ?#[0-9a-fA-F]{6} ?|[a-z#]{0,8})",
        ) {
            let outcome = EventInput::check(
                &title,
                description.as_deref(),
                &color,
                wall("2026-09-01 08:00:00"),
                wall("2026-09-01 09:00:00"),
            );
            let expected = input::required_text(TITLE_FIELD, &title, TITLE_MAX_CHARS)
                .and_then(|title| {
                    input::optional_text(
                        DESCRIPTION_FIELD,
                        description.as_deref(),
                        DESCRIPTION_MAX_CHARS,
                    )
                    .map(|description| (title, description))
                })
                .and_then(|(title, description)| {
                    input::color(COLOR_FIELD, &color).map(|color| (title, description, color))
                });
            match (outcome, expected) {
                (Ok(input), Ok((title, description, color))) => {
                    prop_assert_eq!(input.title(), title.as_str());
                    prop_assert_eq!(input.description(), description.as_deref());
                    prop_assert_eq!(input.color(), color.as_str());
                }
                (Err(error), Err(field)) => prop_assert_eq!(error, EventInputError::Field(field)),
                (outcome, expected) => prop_assert!(
                    false,
                    "check {:?}, the rules {:?}",
                    outcome,
                    expected
                ),
            }
        }

        #[test]
        fn every_sort_of_the_event_list_ends_on_the_id_descending(
            field in proptest::sample::select(SORTABLE.to_vec()),
            descending in any::<bool>(),
        ) {
            let order = if descending { "DESC" } else { "ASC" };
            let query = parse(&LIST, Some(&format!("sort={field}&order={order}")))
                .expect("accepted");
            let terms = query.order();
            prop_assert_eq!(terms[0].column, field);
            prop_assert_eq!(
                terms[0].direction,
                if descending { Direction::Desc } else { Direction::Asc }
            );
            // A sort on the id needs no tie-break; every other one ends on
            // the id descending, whatever its own direction (SHR-03, D157).
            if field == "id" {
                prop_assert_eq!(terms.len(), 1);
            } else {
                prop_assert_eq!(terms.last(), Some(&TIE_BREAK));
            }
        }

        #[test]
        fn a_sort_on_any_other_field_is_refused(field in "[a-zA-Z_]{1,12}") {
            prop_assume!(!SORTABLE.contains(&field.as_str()));
            prop_assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort)
            );
        }
    }
}
