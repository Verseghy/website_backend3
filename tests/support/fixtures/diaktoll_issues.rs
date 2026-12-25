//! The `Diáktoll issues` fixture of public-api.md §17.1, which
//! `GET /api/v1/diaktoll` (§6.14, §7.17) reads:
//!
//! | Row | Date | Published | In the answer |
//! |---|---|---|---|
//! | [`SPRING`] | 17 April 2026, summer time | yes | first, with a cover |
//! | [`SPECIAL`] | the same day | yes | second: its id is lower |
//! | [`LEGACY`] | 15 November 2021, winter time | yes | last: the PDF that the site has shown since 2022 |
//! | [`UNPUBLISHED`] | 12 June 2026 | no | hidden |
//! | [`TRASHED`] | 30 September 2026 | yes | in the trash |
//!
//! **Each hidden row is later than every listed one**, so an answer that let
//! one in would start with it, and each is hidden by one thing alone: it
//! holds everything else that a listed issue holds.
//!
//! **The ids** are in an order of their own, so that a list by the id, either
//! way, or by the date alone, the earliest first, differs from the one of
//! §7.17, which is [`LISTED`].
//!
//! The rules of `super` hold: the rows are written through the model on the
//! fixtures' transaction, with explicit ids, and every live row has its
//! soft-deleted twin with the same values. [`TRASHED`] is in the trash itself
//! and has none. Every text and date is invented (public-api.md §16.2); the
//! path of [`LEGACY`]'s PDF is the one that §17.1 names.

use backend3::models::diaktoll_issues;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, prelude::DateTimeWithTimeZone};

use super::{FixtureWriter, LoadFuture, twin_deleted_at};

/// An issue that the fixture writes, with what the answer must send of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixtureIssue {
    /// The issue's id.
    pub id: i64,
    /// Its title.
    pub title: &'static str,
    /// Its calendar day: the midnight that the column holds, as Budapest's
    /// clocks show it, with their offset, and the text that the answer must
    /// send. In UTC each midnight is on the day before, so an answer that did
    /// not convert it would send another day.
    pub date: (&'static str, &'static str),
    /// Its PDF: the stored path, and the same path as the address must spell
    /// it. Written twice, so that a test compares the encoding with a text
    /// written by hand.
    pub pdf: (&'static str, &'static str),
    /// Its cover, as the PDF; `None` is stored as NULL.
    pub cover_image: Option<(&'static str, &'static str)>,
    /// Whether the public site lists it.
    pub published: bool,
}

/// Listed first: the latest date, and the higher id of that date's two. The
/// names of its files have spaces, accents, parentheses and an upper-case
/// extension.
pub const SPRING: FixtureIssue = FixtureIssue {
    id: 34,
    title: "2026 tavasz: <Zene> & tánc",
    date: ("2026-04-17T00:00:00+02:00", "2026-04-17"),
    pdf: (
        "uploads/diaktoll/2026/tavaszi szám (végleges).pdf",
        "uploads/diaktoll/2026/tavaszi%20sz%C3%A1m%20%28v%C3%A9gleges%29.pdf",
    ),
    cover_image: Some((
        "uploads/borítók/őszi-tavaszi 1.JPG",
        "uploads/bor%C3%ADt%C3%B3k/%C5%91szi-tavaszi%201.JPG",
    )),
    published: true,
};

/// Of the same date as [`SPRING`], with a lower id.
pub const SPECIAL: FixtureIssue = FixtureIssue {
    id: 32,
    title: "Különszám",
    date: SPRING.date,
    pdf: (
        "uploads/diaktoll/kulonszam.PDF",
        "uploads/diaktoll/kulonszam.PDF",
    ),
    cover_image: None,
    published: true,
};

/// The issue whose PDF the site shows today, without a cover. Its id is the
/// highest of the listed ones and its date the earliest.
pub const LEGACY: FixtureIssue = FixtureIssue {
    id: 35,
    title: "2021 ősz",
    date: ("2021-11-15T00:00:00+01:00", "2021-11-15"),
    pdf: (
        "uploads/diaktoll/ujsag_final_2021osz.pdf",
        "uploads/diaktoll/ujsag_final_2021osz.pdf",
    ),
    cover_image: None,
    published: true,
};

/// Not published; otherwise it would be listed first.
pub const UNPUBLISHED: FixtureIssue = FixtureIssue {
    id: 33,
    title: "2026 nyár",
    date: ("2026-06-12T00:00:00+02:00", "2026-06-12"),
    pdf: (
        "uploads/diaktoll/2026nyar.pdf",
        "uploads/diaktoll/2026nyar.pdf",
    ),
    cover_image: None,
    published: false,
};

/// Published and in the trash; otherwise it would be listed first.
pub const TRASHED: FixtureIssue = FixtureIssue {
    id: 36,
    title: "2026 ősz",
    date: ("2026-09-30T00:00:00+02:00", "2026-09-30"),
    pdf: (
        "uploads/diaktoll/2026osz.pdf",
        "uploads/diaktoll/2026osz.pdf",
    ),
    cover_image: None,
    published: true,
};

/// The issues that the site lists, in the order of §7.17.
pub const LISTED: [FixtureIssue; 3] = [SPRING, SPECIAL, LEGACY];

/// The row of `issue`, live.
fn row(issue: &FixtureIssue) -> diaktoll_issues::ActiveModel {
    let midnight: DateTimeWithTimeZone = issue
        .date
        .0
        .parse()
        .unwrap_or_else(|error| panic!("{}: {error}", issue.date.0));
    diaktoll_issues::ActiveModel {
        id: Set(issue.id),
        title: Set(issue.title.to_owned()),
        date: Set(midnight),
        pdf: Set(issue.pdf.0.to_owned()),
        cover_image: Set(issue.cover_image.map(|(stored, _)| stored.to_owned())),
        published: Set(issue.published),
        ..Default::default()
    }
}

/// Loads `Diáktoll issues`: the four live rows with their twins, and
/// [`TRASHED`].
///
/// - `writer`: the fixtures' writer.
pub fn load<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        // Not in the order of the answer, so that the order of the rows in
        // the table does not give it.
        for issue in [SPECIAL, LEGACY, UNPUBLISHED, SPRING] {
            row(&issue).insert(writer.db()).await?;
            writer.twin("diaktoll_issues", issue.id).await?;
        }
        let trashed = diaktoll_issues::ActiveModel {
            deleted_at: Set(Some(twin_deleted_at().fixed_offset())),
            ..row(&TRASHED)
        };
        trashed.insert(writer.db()).await?;
        Ok(())
    })
}
