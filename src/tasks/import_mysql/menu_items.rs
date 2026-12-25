//! The menu step (docs/design/data-migration.md §6.11), the last of the
//! import: `menu_items` from the legacy `menu_items`, in the order that the
//! live site serves today.
//!
//! The rules of the menu are pure (`domain::import_mysql::menu_items`): the
//! checks of the whole menu, the served order with D9, the row and V9. The
//! writing, V1 to V4 and V11, which compares every stored audit instant, read
//! back, with the legacy value, are the shared [`TableWriter`]'s. A menu item
//! names no file, so V7 has nothing to look for.
//!
//! **The order of the rows is data.** The session reads the table without an
//! `ORDER BY` ([`super::source::select_rows_in_physical_order`]), and
//! [`decode`] keeps the rows in the order in which they came: the position of
//! an item that the legacy admin never placed comes from it (§6.11, step 1).
//!
//! In this order:
//!
//! 1. **The checks of the whole menu**, over every row, when the rows are
//!    decoded ([`decode`]) and so before the first table of the run is written
//!    (§4.2). A row that breaks a rule about the menu's shape, such as an item
//!    on a third level, stops both modes. An item that points at nothing (a
//!    missing parent, a `page_link` without its page or with a `link` too) stops
//!    `apply` alone (ADR 0018 §3.6; D402, ADR 0139).
//! 2. **D9** (§8.1): every level with an item without a position needs a
//!    signed `[[menu_unpositioned]]` entry with exactly the order that the
//!    source gives. `apply` stops at the first that does not hold, and a dry
//!    run lists it and goes on with the source's order.
//! 3. **The rows**, parents first, because an item's foreign key names its
//!    parent. A kind, a name or a link that no save would take refuses its row,
//!    which stops `apply` there and which a dry run leaves out, as it does an
//!    item that points at nothing. The step runs after the pages step, whose
//!    rows the `page_link`s name: a page that a dry run left out refuses the
//!    item that links it, and a refused item the items under it. The step works
//!    all of them out first (`Menu::left_out`), so that the items that it writes
//!    stand without a gap.
//! 4. **V9** (§10), on the menu read back as the admin's tree route reads it
//!    ([`check_order`]).

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use chrono::{DateTime, Utc};
use loco_rs::{Error, Result};
use sea_orm::{ActiveValue::Set, ConnectionTrait};

use super::{
    row::{LegacyRow, Unread, decoded, source_rows},
    session::SourceRead,
    writer::{Decoded, EntityRow, EntityTable, TableWriter, TimesPlan},
};
use crate::{
    domain::import_mysql::{
        defects::{Decisions, DefectDetector, PublicPath},
        menu_items::{
            DIGESTS, LEGACY_TABLE, LegacyMenuItem, Menu, MenuPart, TIME_COLUMNS, Unpositioned,
            resolved, verify_order,
        },
        options::Mode,
        pages::{DIGESTS as PAGES, LEGACY_TABLE as LEGACY_PAGES, LegacyPage},
        report::ReportParts,
        source_tables::SourceTable,
        tables::{CheckOutcome, RowRefusal},
        times::ExpectedTimes,
    },
    models::menu_items,
};

/// Every column of `menu_items`. The step does not use `rgt` and `depth`, and
/// names them all the same: only a read of the whole row makes MySQL answer in
/// the physical order of the table
/// (`domain::import_mysql::source_tables::SourceSelect::in_physical_order`).
pub const COLUMNS: [&str; 12] = [
    "id",
    "name",
    "type",
    "link",
    "page_id",
    "parent_id",
    "lft",
    "rgt",
    "depth",
    "created_at",
    "updated_at",
    "deleted_at",
];

/// Decodes the rows of `menu_items`, in the order in which the session read
/// them, and checks the shape of the whole menu against the rules of
/// data-migration.md §6.11 and the ids of the legacy pages, with what the
/// session read of the table, which V1 and V2 compare the target's `menu_items`
/// with.
///
/// - `read`: what the source session read.
/// - `mode`: the run's mode, because an item that points at nothing stops only
///   `apply` here, and is a refused row of a dry run (ADR 0139).
///
/// # Errors
///
/// Those of [`decode_items`] or, once every row can be read, every item that
/// breaks a rule of `mode` about the whole menu ([`Menu::new`]): with a row
/// missing, the items under it would seem to have no parent. Either stops the
/// run before a table is written.
pub fn decode(read: &SourceRead, mode: Mode) -> Result<Decoded<Menu>, Unread> {
    let items = decode_items(read)?;
    let pages = source_rows(
        SourceTable::from_name(LEGACY_PAGES).map_err(Error::msg)?,
        &read.pages,
    )?;
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    Ok(Decoded {
        read: source_rows(table, &read.menu_items)?,
        rows: Menu::new(&items, pages.ids(), mode).map_err(Error::msg)?,
    })
}

/// Decodes the rows of `menu_items`, in the order in which the session read
/// them. The pages step, which reads the links of the menu, takes them from
/// here too (`super::pages::decode`), so that both find the same error in a bad
/// row and the run says it once ([`Unread::into_error`]).
///
/// - `read`: what the source session read.
///
/// # Errors
///
/// Every row with a value that breaks a global rule (§5.3), naming the row and
/// its first such column ([`decoded`]).
pub(super) fn decode_items(read: &SourceRead) -> Result<Vec<LegacyMenuItem>, Unread> {
    let table = SourceTable::from_name(LEGACY_TABLE).map_err(Error::msg)?;
    decoded(read.menu_items.iter().map(|row| {
        let row = LegacyRow::new(table, row, &["id"])?;
        Ok(LegacyMenuItem {
            id: row.id("id")?,
            name: row.text("name")?,
            kind: row.optional_text("type")?,
            link: row.optional_text("link")?,
            page_id: row.optional_reference("page_id")?,
            parent_id: row.optional_reference("parent_id")?,
            lft: row.optional_number("lft")?,
            created_at: row.optional_instant("created_at")?,
            updated_at: row.optional_instant("updated_at")?,
            deleted_at: row.optional_instant("deleted_at")?,
        })
    }))
}

/// Resolves D9, writes the legacy menu items into `menu_items` in the served
/// order, checks their values (V4) and their times (V11), and runs V9 on the
/// stored menu.
///
/// - `writer`: the run's table writer.
/// - `detector`: the run's defect detector, which judges every level with an
///   item without a position against the resolution file.
/// - `source`: the checked legacy menu, with what the session read of the
///   table ([`decode`]).
/// - `pages`: the legacy pages, whose paths the sign-off sheet shows for the
///   items that link them.
/// - `parts`: the run's report, which gains the D9 records, the Menu part and
///   the table report of `menu_items`, also when the step fails.
///
/// A row that a rule of the target refuses, and every item under it
/// ([`Menu::left_out`]), is handed to the writer as refused, which stops `apply`
/// at the first and leaves them out of a dry run (ADR 0047 §2).
///
/// # Errors
///
/// In `apply`, the first D9 problem (a level that no entry covers, or an entry
/// that does not match the source), before an item is written; every error of
/// [`TableWriter::write`]; in both modes, a failed V9; and a failed read of
/// the target.
pub async fn import(
    writer: &TableWriter<'_>,
    detector: &DefectDetector<'_>,
    source: &Decoded<Menu>,
    pages: &[LegacyPage],
    parts: &mut ReportParts,
) -> Result<()> {
    let menu = &source.rows;
    // The pages that a dry run left out: the pages step has run before.
    let refused_pages: &[RowRefusal] = parts
        .tables
        .iter()
        .find(|table| table.table == PAGES.table)
        .map_or(&[], |table| &table.refused);
    let refusals = menu.left_out(refused_pages);
    let left_out: BTreeSet<NonZeroU32> = refusals.iter().map(|(id, _)| *id).collect();
    // Before D9 runs, so that the report of a run that D9 stops lists the
    // items without a position with the places that they would get. Its V9 is
    // "not run" until `check_order` has said how it ended.
    let part = parts.menu.insert(MenuPart::new(menu, &left_out));
    let paths: BTreeMap<i64, PublicPath> = pages
        .iter()
        .filter_map(|page| Some((page.id.get().into(), page.path()?)))
        .collect();
    let levels = menu.levels(&paths, &left_out);
    let placed = menu.placed(&left_out);
    let decisions = detector
        .run(&Unpositioned { left_out }, &levels, &mut parts.defects)
        .map_err(Error::msg)?;

    let mut table = EntityTable::new(source.read.clone(), &DIGESTS);
    table.resolved = resolved(&part.unpositioned);
    for (id, rule) in refusals {
        table.refuse(id, rule);
    }
    let snapshot_at = writer.snapshot_at;
    let mut expected = ExpectedTimes::new(&TIME_COLUMNS);
    for (item, place) in placed {
        // `left_out` holds every item that a rule refuses, so none is here. If
        // one ever were, it would be a refused row and not a silent gap.
        let (snapshot, exempted) = match item.import() {
            Ok(imported) => imported,
            Err(refused) => {
                table.refuse(item.id, refused);
                continue;
            }
        };
        let expected_cells = item.expected_cells(&snapshot, place, snapshot_at);
        table.exempted.extend(exempted);
        let id = i64::from(item.id.get());
        expected
            .insert(id, item.expected_times(snapshot_at).to_vec())
            .map_err(Error::msg)?;
        table.add(EntityRow {
            id: item.id,
            row: menu_items::ActiveModel {
                id: Set(id),
                name: Set(snapshot.name.clone()),
                kind: Set(snapshot.kind.clone()),
                page_id: Set(snapshot.page_id),
                link: Set(snapshot.link.clone()),
                parent_id: Set(place.parent.map(|parent| parent.get().into())),
                position: Set(place.position),
                created_at: Set(item.created_at.unwrap_or(snapshot_at).fixed_offset()),
                updated_at: Set(item.updated_at.unwrap_or(snapshot_at).fixed_offset()),
                created_by: Set(None),
                updated_by: Set(None),
                deleted_at: Set(None),
                deleted_by: Set(None),
            },
            snapshot,
            expected: expected_cells.into(),
        });
    }
    let times: TimesPlan<menu_items::Model> = TimesPlan {
        expected,
        found: stored_times,
    };
    writer.write(table, Some(times), &mut parts.tables).await?;

    // The rows that a dry run left out: the step's own and any other that the
    // database refused.
    let refused: &[RowRefusal] = parts.tables.last().map_or(&[], |table| &table.refused);
    check_order(writer.txn, menu, &decisions, refused, part).await
}

/// Runs V9 (§10): reads the stored menu back in the order of its positions, as
/// the admin's tree route does, and compares it with the served order
/// ([`verify_order`]).
///
/// - `db`: the import's transaction, after the menu was written on it.
/// - `menu`: the checked legacy menu.
/// - `decisions`: what the detector decided for D9.
/// - `refused`: the rows of `menu_items` that a dry run left out.
/// - `part`: the report's Menu part, whose `v9` becomes the outcome, also when
///   the check fails. Nothing else sets it, so a run that skipped the check
///   reports it as not run.
///
/// # Errors
///
/// A menu in another order, which stops both modes, and a failed read of the
/// target, which leaves V9 as not run.
pub async fn check_order<C>(
    db: &C,
    menu: &Menu,
    decisions: &Decisions<Vec<NonZeroU32>>,
    refused: &[RowRefusal],
    part: &mut MenuPart,
) -> Result<()>
where
    C: ConnectionTrait,
{
    let stored: Vec<(i64, Option<i64>)> = menu_items::Model::live_tree(db)
        .await?
        .into_iter()
        .map(|row| (row.id, row.parent_id))
        .collect();
    let v9 = verify_order(menu, decisions, refused, &stored);
    part.v9 = if v9.is_ok() {
        CheckOutcome::Passed
    } else {
        CheckOutcome::Failed
    };
    v9.map_err(Error::msg)
}

/// The id of a row read back from `menu_items`, and its instants in the order
/// of `TIME_COLUMNS`, for V11.
fn stored_times(row: &menu_items::Model) -> (i64, Vec<Option<DateTime<Utc>>>) {
    (
        row.id,
        vec![Some(row.created_at.to_utc()), Some(row.updated_at.to_utc())],
    )
}
