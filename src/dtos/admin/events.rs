//! Wire types of the school calendar's events, „események” (parity EVT-01,
//! EVT-03).
//!
//! `GET /api/admin/events` answers a `ListResponse<EventResponse>`
//! (`super::list`), and `GET /api/admin/events/{id}` one [`EventResponse`].
//! The writes, with the `version` that an edit states (ADR 0064), come with
//! the event forms.

use serde::Serialize;
use ts_rs::TS;

use crate::dtos::shared::EventWallTime;

/// An event as the admin reads it, in the „Események” list.
///
/// The start and the end are the Europe/Budapest wall times that the
/// school's clocks show (`EventWallTime`): show them as they are, never
/// through a JavaScript `Date`. The list sorts on the fields of the same
/// name: `title`, `description`, `starts_at`, `ends_at` and `id`; it refuses
/// a sort on any other field. A sort on the start or the end goes by the
/// instant, which in the repeated autumn hour differs from the order of the
/// wall times.
// The doc comment above is exported into the TypeScript binding. The audit
// columns are left out until a screen shows them: the history panel reads
// them from the revisions (ADR 0011 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../admin/src/bindings/")]
pub struct EventResponse {
    /// The event's id.
    #[ts(type = "number")]
    pub id: i64,
    /// The event's title.
    pub title: String,
    /// The event's description, plain text, or `null` for none.
    pub description: Option<String>,
    /// The event's colour on the public calendar, `#rrggbb`.
    pub color: String,
    /// When the event starts, as a Europe/Budapest wall time
    /// `YYYY-MM-DD HH:MM:SS`.
    pub starts_at: EventWallTime,
    /// When the event ends, as a Europe/Budapest wall time
    /// `YYYY-MM-DD HH:MM:SS`. It never ends before it starts, although in
    /// the repeated autumn hour an end in winter time may read earlier than
    /// a start in summer time. A whole-day event ends at 23:59 of its last
    /// day (parity EVT-03).
    pub ends_at: EventWallTime,
}
