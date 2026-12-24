//! The colleague fixtures of public-api.md §17.1 that
//! `GET /api/v1/colleagues` (§7.13) reads:
//!
//! | Fixture | Rows |
//! |---|---|
//! | `Hungarian order` | the nine names of [`HUNGARIAN_ORDER`], whose ids are in neither the order of the names nor its reverse |
//! | `Categories` | [`CATEGORIES`], one colleague in each of the five categories, the first with every free text |
//! | `Awards` | [`AWARDS`], whose awards are two lines |
//! | `Colleague photo` | [`PHOTO`], whose stored file name has a space, accents and an upper-case extension |
//! | `Trashed colleague` | [`TRASHED`], in the trash, whose name stands between two of `Hungarian order` |
//!
//! The rules of `super` hold: the rows are written through the model on the
//! fixtures' transaction, never through the admin. Ids are explicit and
//! differ across the fixtures, so that all of them load together, and every
//! live colleague has its soft-deleted twin, which has the live one's name
//! and so would stand right beside it. Every name is invented (public-api.md
//! §16.2).

use backend3::{domain::colleagues::ColleagueCategory, models::colleagues};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, DbErr};

use super::{FixtureWriter, LoadFuture, twin_deleted_at};

/// A colleague that a fixture writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The colleague's id.
    pub id: i64,
    /// The name, as stored.
    pub name: &'static str,
    /// The jobs.
    pub jobs: Option<&'static str>,
    /// The subjects.
    pub subjects: Option<&'static str>,
    /// The other roles.
    pub roles: Option<&'static str>,
    /// The awards, one per line.
    pub awards: Option<&'static str>,
    /// The bare file name of the photo in `colleagues_images/`.
    pub image: Option<&'static str>,
    /// The heading.
    pub category: ColleagueCategory,
}

/// A colleague of whom nothing but the name and the heading is stored.
const fn bare(id: i64, name: &'static str, category: ColleagueCategory) -> Row {
    Row {
        id,
        name,
        jobs: None,
        subjects: None,
        roles: None,
        awards: None,
        image: None,
        category,
    }
}

/// `Hungarian order`: the names of §17.1 in the order of §7.13. The fixture
/// writes them by id, so neither the ids nor the order of the rows in the
/// table give the answer.
pub const HUNGARIAN_ORDER: [Row; 9] = [
    bare(105, "Ábrahám Éva", ColleagueCategory::Teachers),
    bare(102, "Adorján Kata", ColleagueCategory::Teachers),
    bare(109, "Dr. Cinege Bálint", ColleagueCategory::Teachers),
    bare(101, "Cukor Dénes", ColleagueCategory::Teachers),
    bare(107, "Csonka Ilona", ColleagueCategory::Teachers),
    bare(103, "Ormos Péter", ColleagueCategory::Teachers),
    bare(108, "Őszi Gábor", ColleagueCategory::Teachers),
    bare(106, "Zala Ottó", ColleagueCategory::Teachers),
    bare(104, "Zsoldos Mária", ColleagueCategory::Teachers),
];

/// `Categories`: one colleague in each category, by name. The codes are in
/// neither the order of the names nor its reverse.
pub const CATEGORIES: [Row; 5] = [
    Row {
        jobs: Some("igazgató"),
        subjects: Some("magyar nyelv és irodalom,\ntörténelem"),
        roles: Some("munkaközösség-vezető"),
        awards: Some("Kitüntető oklevél"),
        image: Some("bodza.png"),
        ..bare(203, "Bodza Anna", ColleagueCategory::Management)
    },
    bare(201, "Fenyő Balázs", ColleagueCategory::Maintenance),
    bare(204, "Kökény Csilla", ColleagueCategory::Teachers),
    bare(202, "Nyír Dániel", ColleagueCategory::Administration),
    bare(205, "Tölgy Emese", ColleagueCategory::Lecturers),
];

/// `Awards`: a colleague with two awards, one on each line.
pub const AWARDS: Row = Row {
    awards: Some("Első próbadíj (2019)\nMásodik próbadíj (2023)"),
    ..bare(301, "Gyertyán Flóra", ColleagueCategory::Teachers)
};

/// `Colleague photo`: a colleague whose photo's file name has a space,
/// accents and an upper-case extension.
pub const PHOTO: Row = Row {
    image: Some("hárs géza őszi fotó.JPG"),
    ..bare(401, "Hárs Géza", ColleagueCategory::Lecturers)
};

/// The path of [`PHOTO`]'s file as a media URL writes it, each byte of its
/// space and accents percent-encoded (public-api.md §2.3).
pub const PHOTO_PATH: &str = "colleagues_images/h%C3%A1rs%20g%C3%A9za%20%C5%91szi%20fot%C3%B3.JPG";

/// `Trashed colleague`: a colleague in the trash. Without the trash, the
/// name would stand between `Cukor Dénes` and `Csonka Ilona` of
/// [`HUNGARIAN_ORDER`].
pub const TRASHED: Row = bare(501, "Dr. Cukor Hugó", ColleagueCategory::Teachers);

/// Writes `row`, and its twin unless it is in the trash itself.
///
/// - `writer`: the fixtures' writer.
/// - `row`: the colleague.
/// - `trashed`: whether it is in the trash.
async fn write_row(writer: &mut FixtureWriter<'_>, row: Row, trashed: bool) -> Result<(), DbErr> {
    let text = |value: Option<&str>| Set(value.map(str::to_owned));
    let mut colleague = colleagues::ActiveModel {
        id: Set(row.id),
        name: Set(row.name.to_owned()),
        jobs: text(row.jobs),
        subjects: text(row.subjects),
        roles: text(row.roles),
        awards: text(row.awards),
        image: text(row.image),
        category: Set(row.category.code()),
        ..Default::default()
    };
    if trashed {
        colleague.deleted_at = Set(Some(twin_deleted_at().fixed_offset()));
    }
    colleague.insert(writer.db()).await?;
    if !trashed {
        writer.twin("colleagues", row.id).await?;
    }
    Ok(())
}

/// Writes live colleagues by id, each with its twin.
async fn write_live<const N: usize>(
    writer: &mut FixtureWriter<'_>,
    mut rows: [Row; N],
) -> Result<(), DbErr> {
    rows.sort_unstable_by_key(|row| row.id);
    for row in rows {
        write_row(writer, row, false).await?;
    }
    Ok(())
}

/// `Hungarian order`: nine names that a byte order would sort otherwise,
/// written in another order than theirs.
///
/// - `writer`: the fixtures' writer.
pub fn load_hungarian_order<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write_live(writer, HUNGARIAN_ORDER))
}

/// `Categories`: a colleague in each category 0 to 4.
///
/// - `writer`: the fixtures' writer.
pub fn load_categories<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write_live(writer, CATEGORIES))
}

/// `Awards`: a colleague with two lines of awards.
///
/// - `writer`: the fixtures' writer.
pub fn load_awards<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write_live(writer, [AWARDS]))
}

/// `Colleague photo`: a colleague whose photo's address needs encoding.
///
/// - `writer`: the fixtures' writer.
pub fn load_colleague_photo<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write_live(writer, [PHOTO]))
}

/// `Trashed colleague`: a colleague in the trash, who is no live row's twin.
///
/// - `writer`: the fixtures' writer.
pub fn load_trashed_colleague<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(write_row(writer, TRASHED, true))
}
