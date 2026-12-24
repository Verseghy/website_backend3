//! The event fixtures of public-api.md §17.1 that
//! `GET /api/v1/events/{year}/{month}` (§6.7, §7.10) reads:
//!
//! | Fixture | Rows |
//! |---|---|
//! | `Last grid Sunday` | [`LAST_SUNDAY`], on 2026-10-04, the last day of September's grid |
//! | `Across the grid start` | [`ACROSS_START`], from 2026-08-25 to 2026-09-01 |
//! | `Touching the edges` | [`ENDS_AT_START`], which ends exactly at the start of September's grid, and [`STARTS_AT_END`], which starts exactly at its end; and beside each the event a second on the other side of the bound, [`ENDS_BEFORE_START`] and [`STARTS_BEFORE_END`] |
//! | `All-day convention` | [`ALL_DAY`], from 00:01:00 to 23:59:00 |
//! | `Odd seconds` | [`ODD_SECONDS`], which starts at 00:00:52 |
//! | `Summer and winter` | [`SUMMER`] in July and [`WINTER`] in January |
//! | `Autumn overlap` | [`FIRST_PASS`] and [`SECOND_PASS`], one in each pass of the hour that the clocks repeat on 2026-10-25; the second starts later and its text is the earlier one |
//! | `Same start` | [`SAME_START_LOW`] and [`SAME_START_HIGH`], written in the reverse of their id order |
//! | `Trashed event` | [`TRASHED`], in the trash, on a day of September |
//!
//! September's grid runs from 2026-08-31 00:00 to 2026-10-05 00:00 in
//! Budapest (§7.10). Most fixtures have their events on it, and none has a
//! start that another fixture's event has too, so that they load together and
//! one answer shows all of them.
//!
//! **Each time is written twice**, as the instant that the column holds and
//! as the wall time that the answer must send, so that a test compares the
//! conversion with a text written by hand and not with the code that it
//! tests. The second pass of the repeated hour can be stored only this way: a
//! save takes the first (ADR 0010 point 6).
//!
//! The rules of `super` hold: the rows are written through the model on the
//! fixtures' transaction, with explicit ids from each fixture's own hundred.
//! Every live event has its soft-deleted twin with the same times, so an
//! answer that forgets the trash lists every event twice. The `Trashed event`
//! is in the trash itself and has none. Every value is invented
//! (public-api.md §16.2).

use backend3::models::events;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, DbErr, prelude::DateTimeWithTimeZone};

use super::{FixtureWriter, LoadFuture, twin_deleted_at};

/// An event that a fixture writes, with what the answer must send of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureEvent {
    /// The event's id.
    pub id: i64,
    /// Its title.
    pub title: &'static str,
    /// Its description; `None` is stored as NULL.
    pub description: Option<&'static str>,
    /// Its colour.
    pub color: &'static str,
    /// The start: the stored instant, RFC 3339, and its Budapest wall time,
    /// the answer's `dateFrom`.
    pub from: (&'static str, &'static str),
    /// The end, the same way, the answer's `dateTo`.
    pub to: (&'static str, &'static str),
}

/// Shorthand for the constants below, whose description is NULL.
const fn event(
    id: i64,
    title: &'static str,
    color: &'static str,
    from: (&'static str, &'static str),
    to: (&'static str, &'static str),
) -> FixtureEvent {
    FixtureEvent {
        id,
        title,
        description: None,
        color,
        from,
        to,
    }
}

/// `Last grid Sunday`: on the last day of September's grid, a day of October.
pub const LAST_SUNDAY: FixtureEvent = FixtureEvent {
    description: Some("Gyülekező a tornateremnél.\nEsőben is megtartjuk."),
    ..event(
        101,
        "Családi sportnap",
        "#43a047",
        ("2026-10-04T07:00:00Z", "2026-10-04 09:00:00"),
        ("2026-10-04T11:30:00Z", "2026-10-04 13:30:00"),
    )
};

/// `Across the grid start`: starts six days before September's grid and ends
/// on its second day.
pub const ACROSS_START: FixtureEvent = event(
    201,
    "Gólyatábor",
    "#1E88E5",
    ("2026-08-25T08:00:00Z", "2026-08-25 10:00:00"),
    ("2026-09-01T10:00:00Z", "2026-09-01 12:00:00"),
);

/// `Touching the edges`: ends exactly at the start of September's grid.
pub const ENDS_AT_START: FixtureEvent = event(
    301,
    "Nyárbúcsúztató",
    "#fdd835",
    ("2026-08-30T16:00:00Z", "2026-08-30 18:00:00"),
    ("2026-08-30T22:00:00Z", "2026-08-31 00:00:00"),
);

/// `Touching the edges`: ends a second before the start of September's grid.
pub const ENDS_BEFORE_START: FixtureEvent = event(
    302,
    "Kertmozi",
    "#fdd835",
    ("2026-08-30T17:00:00Z", "2026-08-30 19:00:00"),
    ("2026-08-30T21:59:59Z", "2026-08-30 23:59:59"),
);

/// `Touching the edges`: starts a second before the end of September's grid.
pub const STARTS_BEFORE_END: FixtureEvent = event(
    303,
    "Csillagles",
    "#8e24aa",
    ("2026-10-04T21:59:59Z", "2026-10-04 23:59:59"),
    ("2026-10-05T01:00:00Z", "2026-10-05 03:00:00"),
);

/// `Touching the edges`: starts exactly at the end of September's grid.
pub const STARTS_AT_END: FixtureEvent = event(
    304,
    "Papírgyűjtés",
    "#8e24aa",
    ("2026-10-04T22:00:00Z", "2026-10-05 00:00:00"),
    ("2026-10-09T12:00:00Z", "2026-10-09 14:00:00"),
);

/// `All-day convention`: a whole day as the old admin's editors entered it.
pub const ALL_DAY: FixtureEvent = event(
    401,
    "Tanítás nélküli munkanap",
    "#e53935",
    ("2026-09-15T22:01:00Z", "2026-09-16 00:01:00"),
    ("2026-09-16T21:59:00Z", "2026-09-16 23:59:00"),
);

/// `Odd seconds`: starts 52 seconds after midnight.
pub const ODD_SECONDS: FixtureEvent = event(
    501,
    "Pályaorientációs nap",
    "#00897B",
    ("2026-09-22T22:00:52Z", "2026-09-23 00:00:52"),
    ("2026-09-23T12:15:00Z", "2026-09-23 14:15:00"),
);

/// `Summer and winter`: in summer time, two hours ahead of UTC.
pub const SUMMER: FixtureEvent = event(
    601,
    "Vízitúra",
    "#039be5",
    ("2026-07-08T06:00:00Z", "2026-07-08 08:00:00"),
    ("2026-07-08T21:30:00Z", "2026-07-08 23:30:00"),
);

/// `Summer and winter`: in winter time, one hour ahead of UTC. In UTC it ends
/// on the day before its Budapest day.
pub const WINTER: FixtureEvent = event(
    602,
    "Félévi vizsga",
    "#6d4c41",
    ("2026-01-14T07:00:00Z", "2026-01-14 08:00:00"),
    ("2026-01-14T23:30:00Z", "2026-01-15 00:30:00"),
);

/// `Autumn overlap`: in the first pass of the repeated hour, summer time. Its
/// id is the higher one and its text the later one, although it comes first.
pub const FIRST_PASS: FixtureEvent = event(
    702,
    "Őszi óraátállítás, nyári idő",
    "#3949ab",
    ("2026-10-25T00:45:00Z", "2026-10-25 02:45:00"),
    ("2026-10-25T00:50:10Z", "2026-10-25 02:50:10"),
);

/// `Autumn overlap`: in the second pass of the repeated hour, winter time.
pub const SECOND_PASS: FixtureEvent = event(
    701,
    "Őszi óraátállítás, téli idő",
    "#3949ab",
    ("2026-10-25T01:15:00Z", "2026-10-25 02:15:00"),
    ("2026-10-25T01:20:10Z", "2026-10-25 02:20:10"),
);

/// `Same start`: the lower id, which ends later.
pub const SAME_START_LOW: FixtureEvent = event(
    801,
    "Szülői értekezlet",
    "#f4511e",
    ("2026-09-10T15:00:00Z", "2026-09-10 17:00:00"),
    ("2026-09-10T17:00:00Z", "2026-09-10 19:00:00"),
);

/// `Same start`: the higher id, written first.
pub const SAME_START_HIGH: FixtureEvent = event(
    802,
    "Fogadóóra",
    "#7cb342",
    ("2026-09-10T15:00:00Z", "2026-09-10 17:00:00"),
    ("2026-09-10T16:00:00Z", "2026-09-10 18:00:00"),
);

/// `Trashed event`: in the trash.
pub const TRASHED: FixtureEvent = event(
    901,
    "Elmaradt kirándulás",
    "#546e7a",
    ("2026-09-18T06:00:00Z", "2026-09-18 08:00:00"),
    ("2026-09-18T14:00:00Z", "2026-09-18 16:00:00"),
);

/// Every fixture of this module, by its §17.1 name.
pub const NAMES: [&str; 9] = [
    "Last grid Sunday",
    "Across the grid start",
    "Touching the edges",
    "All-day convention",
    "Odd seconds",
    "Summer and winter",
    "Autumn overlap",
    "Same start",
    "Trashed event",
];

/// The stored instant `text`, RFC 3339.
fn instant(text: &str) -> DateTimeWithTimeZone {
    text.parse()
        .unwrap_or_else(|error| panic!("{text}: {error}"))
}

/// The row of `event`, live.
fn row(event: &FixtureEvent) -> events::ActiveModel {
    events::ActiveModel {
        id: Set(event.id),
        title: Set(event.title.to_owned()),
        description: Set(event.description.map(str::to_owned)),
        color: Set(event.color.to_owned()),
        starts_at: Set(instant(event.from.0)),
        ends_at: Set(instant(event.to.0)),
        ..Default::default()
    }
}

/// Writes each of `events` with its soft-deleted twin, in order.
///
/// - `writer`: the fixtures' writer.
/// - `events`: the live rows.
async fn write(writer: &mut FixtureWriter<'_>, events: &[FixtureEvent]) -> Result<(), DbErr> {
    for event in events {
        row(event).insert(writer.db()).await?;
        writer.twin("events", event.id).await?;
    }
    Ok(())
}

/// Loads `Last grid Sunday`: [`LAST_SUNDAY`].
///
/// - `writer`: the fixtures' writer.
pub fn load_last_grid_sunday<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(writer, &[LAST_SUNDAY]))
}

/// Loads `Across the grid start`: [`ACROSS_START`].
///
/// - `writer`: the fixtures' writer.
pub fn load_across_the_grid_start<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(writer, &[ACROSS_START]))
}

/// Loads `Touching the edges`: the two events at the bounds of September's
/// grid and the two a second on their other side.
///
/// - `writer`: the fixtures' writer.
pub fn load_touching_the_edges<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(
        writer,
        &[
            ENDS_AT_START,
            ENDS_BEFORE_START,
            STARTS_BEFORE_END,
            STARTS_AT_END,
        ],
    ))
}

/// Loads `All-day convention`: [`ALL_DAY`].
///
/// - `writer`: the fixtures' writer.
pub fn load_all_day_convention<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(writer, &[ALL_DAY]))
}

/// Loads `Odd seconds`: [`ODD_SECONDS`].
///
/// - `writer`: the fixtures' writer.
pub fn load_odd_seconds<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(writer, &[ODD_SECONDS]))
}

/// Loads `Summer and winter`: [`SUMMER`] and [`WINTER`].
///
/// - `writer`: the fixtures' writer.
pub fn load_summer_and_winter<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(writer, &[SUMMER, WINTER]))
}

/// Loads `Autumn overlap`: [`SECOND_PASS`] and [`FIRST_PASS`].
///
/// - `writer`: the fixtures' writer.
pub fn load_autumn_overlap<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(writer, &[SECOND_PASS, FIRST_PASS]))
}

/// Loads `Same start`: [`SAME_START_HIGH`], then [`SAME_START_LOW`].
///
/// - `writer`: the fixtures' writer.
pub fn load_same_start<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write(writer, &[SAME_START_HIGH, SAME_START_LOW]))
}

/// Loads `Trashed event`: [`TRASHED`], in the trash and without a twin.
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_event<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        let trashed = events::ActiveModel {
            deleted_at: Set(Some(twin_deleted_at().fixed_offset())),
            ..row(&TRASHED)
        };
        trashed.insert(writer.db()).await?;
        Ok(())
    })
}
