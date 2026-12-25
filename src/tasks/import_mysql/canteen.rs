//! The canteen steps (docs/design/data-migration.md §6.6-§6.8): `dishes`
//! from the legacy `canteen_menus`, `canteen_days` from `canteen_data` and
//! `canteen_day_dishes` from `canteen_pivot_menus_data`, in that order
//! (§4.3), each through the shared [`TableWriter`].
//!
//! The rules are pure (`domain::import_mysql::canteen`): a dish's name is
//! copied verbatim and its course code must be 0 to 2; a day's date becomes
//! its Europe/Budapest midnight, and its audit values are read as Budapest
//! wall time before the run's `canteen_audit_local_before` and as UTC from
//! it on (§5.2); a day's dishes take the positions 0 to 2 by course, then by
//! dish id. Dishes with equal names stay apart, and a dish that no day uses
//! is imported like any other (parity DSH-03). Every table runs V4,
//! and both entity tables V11 as well: every stored time gives back its
//! legacy value, the dishes' audit instants, each day's midnight and each
//! day's audit values by the same cut-off.
//!
//! D6 (§6.7, §8.1), two or more days on one date, runs first, before
//! anything is written: the run's detector pairs every such date with its
//! `[[canteen_duplicate]]` entry (`DuplicateDates`), so `apply` stops at a
//! date that no entry covers or whose `expect_ids` no longer name every day
//! on it, while a dry run keeps the proposed default (the day with the most
//! dishes; on a tie, the later id) and fails at its end. Each other day of
//! a resolved date leaves `canteen_days` through `EntityTable::drop_row` by
//! D6, which V1 and V2 take off as a documented delta (`DOCUMENTED_DROPS`),
//! its links leave `canteen_day_dishes` through `JoinTable::drop_rows` by
//! D6, whose count V1 takes off as the delta that §10 documents for that
//! table (`DOCUMENTED_LINK_DROPS`), and the table's activity entry records
//! every day of the resolved dates under `D6` (§5.4). The days' menus,
//! the one content of the sign-off sheet, are handed over beside the
//! Defects part, before the detector runs (`ReportParts::duplicate_menus`,
//! ADR 0047 §3).
//!
//! D7 (§8.1): the days that D6 keeps with fewer than two dishes are
//! imported unchanged. The run's detector lists each on the sign-off sheet,
//! with its date, and in the report's Defects part, and the day is an
//! exempted row of its table (`Exemption::DishCount`, §4.3).
//!
//! A row that a rule of the target refuses (a blank dish name, an unknown
//! course, a day without a stored midnight, a wall time that the spring
//! change skips, and the tables' constraints, such as a link to a dish that
//! does not exist or a fourth dish of one day) stops `apply`, naming the
//! table, the row and the rule; a dry run lists it and goes on without it
//! (ADR 0047 §2). A link of a dish or a day that a dry run left out is
//! refused in its turn, by its foreign key. The canteen tables name no file,
//! so V7 has nothing to look for.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};
use sea_orm::ActiveValue::Set;

use super::{
    row::{LegacyRow, Unread, decoded, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, JoinRow, JoinTable, TableWriter, TimesPlan},
};
use crate::{
    domain::import_mysql::{
        canteen::{
            CountedDay, DAY_DIGESTS, DAY_DISH_DIGESTS, DAY_TIME_COLUMNS, DISH_DIGESTS,
            DISH_TIME_COLUMNS, DayDrops, DayLinks, DuplicateDates, FewDishes, LEGACY_DAYS,
            LEGACY_DISHES, LEGACY_LINKS, LegacyDay, LegacyDayDish, LegacyDish, counted_days,
            day_links, duplicate_menus,
        },
        defects::{DefectDetector, DefectId},
        options::CanteenAuditLocalBefore,
        report::ReportParts,
        source_tables::SourceTable,
        times::ExpectedTimes,
        values::RowKey,
    },
    models::{canteen_day_dishes, canteen_days, dishes},
};

/// The columns of `canteen_menus` that the step reads, all of them.
pub const DISH_COLUMNS: [&str; 5] = ["id", "menu", "type", "created_at", "updated_at"];

/// The columns of `canteen_data` that the step reads, all of them.
pub const DAY_COLUMNS: [&str; 4] = ["id", "date", "created_at", "updated_at"];

/// The columns of `canteen_pivot_menus_data`, which are its primary key, in
/// the order in which a refusal names a link: the day, then the dish.
pub const LINK_COLUMNS: [&str; 2] = ["data_id", "menu_id"];

/// The decoded source rows of the canteen steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCanteen {
    /// Every row of `canteen_menus`, in id order, with what the session read
    /// of it, which V1 and V2 compare `dishes` with.
    pub dishes: Decoded<Vec<LegacyDish>>,
    /// Every row of `canteen_data`, in id order, with what the session read
    /// of it, which V1 and V2 compare `canteen_days` with.
    pub days: Decoded<Vec<LegacyDay>>,
    /// Every row of `canteen_pivot_menus_data`, one link per row read, which
    /// V1 of `canteen_day_dishes` counts.
    pub links: Vec<LegacyDayDish>,
}

/// Decodes the rows that the canteen steps read, with what the session read
/// of `canteen_menus` and `canteen_data`.
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// Every row of the three tables with a value that breaks a global rule
/// (data-migration.md §5.3), naming the row and its first such column
/// ([`decoded`]); a zero `DATE` or `DATETIME` counts as NULL in a column that
/// is `NOT NULL`.
pub fn decode(read: &SourceRead) -> Result<SourceCanteen, Unread> {
    // No `?` between the tables: a bad dish must not hide a bad day.
    let mut unread = Unread::default();
    let dish_table = SourceTable::from_name(LEGACY_DISHES).map_err(Error::msg)?;
    let dishes = unread.keep(decoded(read.dishes.iter().map(|row| {
        let row = LegacyRow::new(dish_table, row, &["id"])?;
        Ok(LegacyDish {
            id: row.id("id")?,
            name: row.text("menu")?,
            course: row.code("type")?,
            created_at: row.utc_datetime("created_at")?,
            updated_at: row.utc_datetime("updated_at")?,
        })
    })));
    let day_table = SourceTable::from_name(LEGACY_DAYS).map_err(Error::msg)?;
    let days = unread.keep(decoded(read.canteen_days.iter().map(|row| {
        let row = LegacyRow::new(day_table, row, &["id"])?;
        Ok(LegacyDay {
            id: row.id("id")?,
            date: row.date("date")?,
            // Read as stored: the run's cut-off decides the zone.
            created_at: row.wall_datetime("created_at")?,
            updated_at: row.wall_datetime("updated_at")?,
        })
    })));
    let link_table = SourceTable::from_name(LEGACY_LINKS).map_err(Error::msg)?;
    let links = unread.keep(decoded(read.canteen_links.iter().map(|row| {
        let row = LegacyRow::new(link_table, row, &LINK_COLUMNS)?;
        Ok(LegacyDayDish {
            day_id: row.reference("data_id")?,
            dish_id: row.reference("menu_id")?,
        })
    })));
    let (Some(dishes), Some(days), Some(links)) = (dishes, days, links) else {
        return Err(unread);
    };
    Ok(SourceCanteen {
        dishes: Decoded {
            read: source_rows(dish_table, &read.dishes)?,
            rows: dishes,
        },
        days: Decoded {
            read: source_rows(day_table, &read.canteen_days)?,
            rows: days,
        },
        links,
    })
}

/// Writes the legacy dishes, canteen days and their links, in that order,
/// and checks the two entity tables' times (V11).
///
/// - `writer`: the run's table writer.
/// - `detector`: the run's defect detector, which decides D6 and lists D7.
/// - `source`: the decoded source rows ([`decode`]).
/// - `cutoff`: the run's `canteen_audit_local_before`, which decides how
///   each audit value of `canteen_data` is read (data-migration.md §5.2).
/// - `parts`: the run's report, which gains the menus of the duplicate
///   dates for the sign-off sheet, the D6 and D7 records and the table
///   reports of the three tables, also when a step fails.
///
/// # Errors
///
/// In `apply`, the first D6 problem (a date that no entry covers, or an
/// entry that does not match the source), before anything is written; and
/// every error of [`TableWriter::write`] and [`TableWriter::write_links`]:
/// in `apply`, the first row that a rule of the target refuses; in both
/// modes, a failed V1 to V4 or V11. D7 has no
/// entries, so it never fails the run.
pub async fn import(
    writer: &TableWriter<'_>,
    detector: &DefectDetector<'_>,
    source: &SourceCanteen,
    cutoff: CanteenAuditLocalBefore,
    parts: &mut ReportParts,
) -> Result<()> {
    let courses: BTreeMap<i64, u16> = source
        .dishes
        .rows
        .iter()
        .map(|dish| (i64::from(dish.id.get()), dish.course))
        .collect();

    // D6 compares every day with every legacy link it has, and the editors
    // see the menus that the source holds, whatever D6 decides. The menus
    // are handed over before the detector runs, so that a run that stops at
    // D6 still shows them on its sign-off sheet.
    let every_link = day_links(&source.links, &courses, &BTreeSet::new());
    parts.duplicate_menus = duplicate_menus(&source.days.rows, &source.dishes.rows, &every_link);
    let counted = counted_days(&source.days.rows, &every_link.dish_counts());
    let decisions = detector
        .run(&DuplicateDates, &counted, &mut parts.defects)
        .map_err(Error::msg)?;
    let drops = DayDrops::from(&decisions);
    let links = day_links(&source.links, &courses, drops.dropped());

    // D7 has no entries: its days are listed and imported unchanged, so the
    // decisions hold nothing for the step to apply. A day that D6 drops is
    // not imported at all, so D7 does not judge it; a kept day has the same
    // links as before the drop.
    let kept_days: Vec<CountedDay> = counted
        .into_iter()
        .filter(|day| !drops.dropped().contains(&i64::from(day.id.get())))
        .collect();
    detector
        .run(&FewDishes, &kept_days, &mut parts.defects)
        .map_err(Error::msg)?;

    import_dishes(writer, &source.dishes, parts).await?;
    import_days(writer, &source.days, &links, &drops, cutoff, parts).await?;
    import_links(writer, source.links.len(), &links, parts).await
}

/// Writes the legacy dishes into `dishes` and checks their values (V4) and
/// their times (V11).
///
/// - `writer`: the run's table writer.
/// - `source`: the decoded dishes, with what the session read of the table.
/// - `parts`: the run's report, which gains the table report of `dishes`.
///
/// # Errors
///
/// Those of [`TableWriter::write`].
async fn import_dishes(
    writer: &TableWriter<'_>,
    source: &Decoded<Vec<LegacyDish>>,
    parts: &mut ReportParts,
) -> Result<()> {
    let mut table = EntityTable::new(source.read.clone(), &DISH_DIGESTS);
    let mut expected = ExpectedTimes::new(&DISH_TIME_COLUMNS);
    for dish in &source.rows {
        let (imported, exempted) = match dish.import() {
            Ok(imported) => imported,
            Err(refused) => {
                table.refuse(dish.id, refused);
                continue;
            }
        };
        table.exempted.extend(exempted);
        expected
            .insert(dish.id.get().into(), dish.expected_times().to_vec())
            .map_err(Error::msg)?;
        table.add(EntityRow {
            id: dish.id,
            row: dishes::ActiveModel {
                id: Set(dish.id.get().into()),
                name: Set(imported.name.clone()),
                course: Set(imported.course.code()),
                created_at: Set(dish.created_at.fixed_offset()),
                updated_at: Set(dish.updated_at.fixed_offset()),
                created_by: Set(None),
                updated_by: Set(None),
                deleted_at: Set(None),
                deleted_by: Set(None),
            },
            expected: dish.expected_cells().into(),
            snapshot: imported,
        });
    }
    let times: TimesPlan<dishes::Model> = TimesPlan {
        expected,
        found: stored_dish_times,
    };
    writer.write(table, Some(times), &mut parts.tables).await
}

/// Writes the legacy days into `canteen_days`, each with its dishes in its
/// revision snapshot, and checks their values (V4) and their times (V11).
///
/// - `writer`: the run's table writer.
/// - `source`: the decoded days, with what the session read of the table.
/// - `links`: the positioned links, from which each day's dish ids come.
/// - `drops`: the days that D6 drops, which are not written and which V1
///   and V2 take off as a documented delta, and the days of every date it
///   resolves, which the table's activity entry records.
/// - `cutoff`: the run's `canteen_audit_local_before`.
/// - `parts`: the run's report, which gains the table report of
///   `canteen_days`.
///
/// # Errors
///
/// Those of [`TableWriter::write`].
async fn import_days(
    writer: &TableWriter<'_>,
    source: &Decoded<Vec<LegacyDay>>,
    links: &DayLinks,
    drops: &DayDrops,
    cutoff: CanteenAuditLocalBefore,
    parts: &mut ReportParts,
) -> Result<()> {
    let mut table = EntityTable::new(source.read.clone(), &DAY_DIGESTS);
    if !drops.resolved().is_empty() {
        table
            .resolved
            .insert(DefectId::D6, drops.resolved().clone());
    }
    let mut expected = ExpectedTimes::new(&DAY_TIME_COLUMNS);
    for day in &source.rows {
        let id = i64::from(day.id.get());
        if drops.dropped().contains(&id) {
            table.drop_row(day.id, DefectId::D6);
            continue;
        }
        let (imported, exempted) = match day.import(cutoff, links.dish_ids(id)) {
            Ok(imported) => imported,
            Err(refused) => {
                table.refuse(day.id, refused);
                continue;
            }
        };
        table.exempted.extend(exempted);
        expected
            .insert(id, day.expected_times(cutoff).to_vec())
            .map_err(Error::msg)?;
        table.add(EntityRow {
            id: day.id,
            row: canteen_days::ActiveModel {
                id: Set(id),
                date: Set(imported.midnight.fixed_offset()),
                created_at: Set(imported.created_at.fixed_offset()),
                updated_at: Set(imported.updated_at.fixed_offset()),
                created_by: Set(None),
                updated_by: Set(None),
                deleted_at: Set(None),
                deleted_by: Set(None),
            },
            expected: day.expected_cells(&imported).into(),
            snapshot: imported.snapshot,
        });
    }
    let times: TimesPlan<canteen_days::Model> = TimesPlan {
        expected,
        found: stored_day_times,
    };
    writer.write(table, Some(times), &mut parts.tables).await
}

/// Writes the positioned links into `canteen_day_dishes` (V1, V4).
///
/// - `writer`: the run's table writer.
/// - `source_rows`: how many rows the session read of
///   `canteen_pivot_menus_data`, one link each.
/// - `links`: the positioned links, and how many were dropped with a day
///   that D6 drops, which V1 takes off as the delta that data-migration.md
///   §10 documents for the table.
/// - `parts`: the run's report, which gains the table report of
///   `canteen_day_dishes`.
///
/// # Errors
///
/// Those of [`TableWriter::write_links`].
async fn import_links(
    writer: &TableWriter<'_>,
    source_rows: usize,
    links: &DayLinks,
    parts: &mut ReportParts,
) -> Result<()> {
    let link_table = SourceTable::from_name(LEGACY_LINKS).map_err(Error::msg)?;
    let mut table = JoinTable::new(link_table, source_rows, &DAY_DISH_DIGESTS);
    table.drop_rows(links.dropped, DefectId::D6);
    for link in &links.links {
        table.add(JoinRow {
            key: RowKey::new(vec![
                (LINK_COLUMNS[0], link.day_id),
                (LINK_COLUMNS[1], link.dish_id),
            ]),
            row: canteen_day_dishes::ActiveModel {
                canteen_day_id: Set(link.day_id),
                dish_id: Set(link.dish_id),
                position: Set(link.position),
            },
            expected: link.expected_cells().into(),
        });
    }
    writer.write_links(table, &mut parts.tables).await
}

/// The id of a row read back from `dishes`, and its instants in the order of
/// `DISH_TIME_COLUMNS`, for V11.
fn stored_dish_times(row: &dishes::Model) -> (i64, Vec<Option<DateTime<Utc>>>) {
    (
        row.id,
        vec![Some(row.created_at.to_utc()), Some(row.updated_at.to_utc())],
    )
}

/// The id of a row read back from `canteen_days`, and its instants in the
/// order of `DAY_TIME_COLUMNS`, for V11.
fn stored_day_times(row: &canteen_days::Model) -> (i64, Vec<Option<DateTime<Utc>>>) {
    (
        row.id,
        vec![
            Some(row.date.to_utc()),
            Some(row.created_at.to_utc()),
            Some(row.updated_at.to_utc()),
        ],
    )
}
