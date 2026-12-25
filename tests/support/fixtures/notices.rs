//! The `Notices` fixture of public-api.md §17.1, which `GET /api/v1/notices`
//! (§6.11, §7.14) reads. Its "now" is [`SUITE_NOW`], the instant that the
//! global suite runs at:
//!
//! | Row | Priority | End of the visibility | At [`SUITE_NOW`] |
//! |---|---|---|---|
//! | [`URGENT`] | `high` | in winter | listed |
//! | [`STANDING`] | `medium` | none | listed |
//! | [`MINOR`] | `low` | in summer | listed |
//! | [`EXPIRED`] | `high` | the evening before | gone |
//! | [`ENDS_NOW`] | `high` | exactly then | gone |
//! | [`ENDS_NEXT`] | `medium` | a second later | listed, for that second |
//! | [`TRASHED`] | `high` | none | in the trash |
//!
//! **Each hidden row has a listed one beside it that differs in what hides
//! it**: [`EXPIRED`] and [`ENDS_NOW`] an end that is still to come
//! ([`URGENT`], and [`ENDS_NEXT`] a second away), and [`TRASHED`] a live
//! notice without an end ([`STANDING`]). And each of the hidden ones is
//! `high`, so an answer that let one in would list it at the top.
//!
//! **The ids** are in an order of their own, so that a list by the id, either
//! way, or by the priority as a word (`high`, `low`, `medium`), either way,
//! differs from the one of §7.14, which is [`LISTED`]. The two `medium` ones
//! show that the newest of one priority comes first.
//!
//! The rules of `super` hold: the rows are written through the model on the
//! fixtures' transaction, with explicit ids, and every live row has its
//! soft-deleted twin with the same values, the expired ones too, because they
//! are public until their end. [`TRASHED`] is in the trash itself and has
//! none. Every text is invented (public-api.md §16.2).

use backend3::models::notices;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, prelude::DateTimeWithTimeZone};

use super::{FixtureWriter, LoadFuture, twin_deleted_at};
use crate::support::public_samples::SUITE_NOW;

/// A notice that the fixture writes, with what the answer must send of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureNotice {
    /// The notice's id.
    pub id: i64,
    /// Its message.
    pub message: &'static str,
    /// Its link; `None` is stored as NULL.
    pub link: Option<&'static str>,
    /// Its priority, as the column and the answer spell it.
    pub priority: &'static str,
    /// The end of its visibility: the instant as Budapest's clocks show it,
    /// with their offset, and the text that the answer must send. Written
    /// twice, so that a test compares the conversion with a text written by
    /// hand. `None` is stored as NULL.
    pub visible_until: Option<(&'static str, &'static str)>,
}

/// Listed first although its id is the lowest; its end is in winter time.
pub const URGENT: FixtureNotice = FixtureNotice {
    id: 21,
    message: "A jövő heti szülői értekezlet a díszteremben lesz.",
    link: Some("/pages/szuloi-ertekezlet"),
    priority: "high",
    visible_until: Some(("2027-01-31T23:59:00+01:00", "2027-01-31T22:59:00Z")),
};

/// Never expires and links nothing.
pub const STANDING: FixtureNotice = FixtureNotice {
    id: 22,
    message: "A porta 7 és 19 óra között hívható.",
    link: None,
    priority: "medium",
    visible_until: None,
};

/// The least prominent one; its end is in summer time.
pub const MINOR: FixtureNotice = FixtureNotice {
    id: 25,
    message: "Megjelent a nyári tábor tájékoztatója.",
    link: Some("https://tabor.example.org/2027?kor=10&nyelv=hu"),
    priority: "low",
    visible_until: Some(("2027-07-15T12:00:00+02:00", "2027-07-15T10:00:00Z")),
};

/// Expired the evening before [`SUITE_NOW`].
pub const EXPIRED: FixtureNotice = FixtureNotice {
    id: 26,
    message: "A keddi fakultáció elmarad.",
    link: None,
    priority: "high",
    visible_until: Some(("2026-10-13T20:00:00+02:00", "2026-10-13T18:00:00Z")),
};

/// Ends exactly at [`SUITE_NOW`].
pub const ENDS_NOW: FixtureNotice = FixtureNotice {
    id: 27,
    message: "Délig nincs meleg víz a tornateremben.",
    link: None,
    priority: "high",
    visible_until: Some(("2026-10-14T12:00:00+02:00", SUITE_NOW)),
};

/// Ends a second after [`SUITE_NOW`].
pub const ENDS_NEXT: FixtureNotice = FixtureNotice {
    id: 23,
    message: "Délig lehet jelentkezni a versenyre.",
    link: Some("/pages/versenyek"),
    priority: "medium",
    visible_until: Some(("2026-10-14T12:00:01+02:00", "2026-10-14T10:00:01Z")),
};

/// In the trash; without that it would be listed at every instant.
pub const TRASHED: FixtureNotice = FixtureNotice {
    id: 28,
    message: "Tévesen felvett értesítés.",
    link: None,
    priority: "high",
    visible_until: None,
};

/// The notices that the fixture shows at [`SUITE_NOW`], in the order of
/// §7.14.
pub const LISTED: [FixtureNotice; 4] = [URGENT, ENDS_NEXT, STANDING, MINOR];

/// The row of `notice`, live.
fn row(notice: &FixtureNotice) -> notices::ActiveModel {
    let instant = |text: &str| -> DateTimeWithTimeZone {
        text.parse()
            .unwrap_or_else(|error| panic!("{text}: {error}"))
    };
    notices::ActiveModel {
        id: Set(notice.id),
        message: Set(notice.message.to_owned()),
        link: Set(notice.link.map(str::to_owned)),
        priority: Set(notice.priority.to_owned()),
        visible_until: Set(notice.visible_until.map(|(stored, _)| instant(stored))),
        ..Default::default()
    }
}

/// Loads `Notices`: the six live rows with their twins, and [`TRASHED`].
///
/// - `writer`: the fixtures' writer.
pub fn load<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        // Not in the order of the answer, so that the order of the rows in
        // the table does not give it.
        for notice in [STANDING, MINOR, ENDS_NOW, URGENT, ENDS_NEXT, EXPIRED] {
            row(&notice).insert(writer.db()).await?;
            writer.twin("notices", notice.id).await?;
        }
        let trashed = notices::ActiveModel {
            deleted_at: Set(Some(twin_deleted_at().fixed_offset())),
            ..row(&TRASHED)
        };
        trashed.insert(writer.db()).await?;
        Ok(())
    })
}
