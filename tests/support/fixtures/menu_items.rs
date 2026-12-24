//! The menu fixtures of public-api.md §17.1 that `GET /api/v1/menu` (§7.11)
//! reads:
//!
//! | Fixture | Rows |
//! |---|---|
//! | `Menu tree` | the `page_link` roots [`SCHOOL`] and [`INFORMATION`]; under them a `page_link`, an `internal_link` and an `external_link`; no list is in the order of its ids |
//! | `Menu edge cases` | the live root [`LINKS`] with two shown items, [`TRASHED_CHILD`] in the trash and [`HIDDEN_CHILD`], a `page_link` to the hidden page; and [`TRASHED_ROOT`] in the trash with the live item [`ORPHAN`] under it |
//!
//! So each child that the menu leaves out for its own reason has a sibling of
//! the same kind that it shows, and the root in the trash stands beside a live
//! one: a menu that is empty, or that drops a whole list, fails too.
//!
//! The items link the pages of the page fixtures (`super::pages`), which a
//! test names before the menu's: `Visible page` and `Hard-coded slug` for
//! `Menu tree`, and `Visible page` and `Hidden page` for `Menu edge cases`.
//! None links a page of `Unlinked page`, whose published page must therefore
//! be absent from the menu.
//!
//! The rules of `super` hold: the rows are written through the model on the
//! fixtures' transaction, never through the admin, which refuses the root in
//! the trash with a live item under it (§17.1). Ids are explicit, and the
//! positions of the live roots differ across the two fixtures, so that both
//! load together. Every live item has its soft-deleted twin, under the same
//! parent and at the same position, which the unique index of the live
//! siblings allows. Every name is invented (public-api.md §16.2); the paths
//! are the public site's own addresses.

use backend3::{domain::menu::MenuItemKind, models::menu_items};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, DbErr};

use super::{
    FixtureWriter, LoadFuture,
    pages::{HARD_CODED, HIDDEN, VISIBLE},
    twin_deleted_at,
};

/// What a fixture's menu item links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The page with this id.
    Page(i64),
    /// This path of the public site.
    Internal(&'static str),
    /// This address of another site.
    External(&'static str),
}

/// A menu item that a fixture writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    /// The item's id.
    pub id: i64,
    /// Its label.
    pub name: &'static str,
    /// What it links.
    pub target: Target,
    /// The item it is under; `None` for a top-level one.
    pub parent: Option<i64>,
    /// Its place among the items of its parent.
    pub position: i32,
}

/// Shorthand for the constants below.
const fn item(
    id: i64,
    name: &'static str,
    target: Target,
    parent: Option<i64>,
    position: i32,
) -> Item {
    Item {
        id,
        name,
        target,
        parent,
        position,
    }
}

// `Menu tree`.

/// The second root, with the lower id; it links the page of `Visible page`.
pub const INFORMATION: Item = item(101, "Tudnivalók", Target::Page(VISIBLE), None, 1);
/// The first root; it links the page of `Hard-coded slug`.
pub const SCHOOL: Item = item(102, "Az iskoláról", Target::Page(HARD_CODED), None, 0);
/// The second item under [`SCHOOL`], with the lower id; it links the same
/// page as [`INFORMATION`].
pub const OPEN_DAYS: Item = item(103, "Nyílt nap", Target::Page(VISIBLE), Some(102), 1);
/// The first item under [`SCHOOL`].
pub const STAFF: Item = item(
    104,
    "Tanáraink",
    Target::Internal("/misc/colleagues"),
    Some(102),
    0,
);
/// The item under [`INFORMATION`].
pub const JOURNAL: Item = item(
    105,
    "Elektronikus napló",
    Target::External("https://naplo.example.org/belepes?iskola=1&nyelv=hu"),
    Some(101),
    0,
);

// `Menu edge cases`.

/// A live root that depends on no page.
pub const LINKS: Item = item(201, "Hasznos", Target::Internal("/archive"), None, 2);
/// An item in the trash under [`LINKS`].
pub const TRASHED_CHILD: Item = item(
    202,
    "Törölt menüpont",
    Target::Internal("/search"),
    Some(201),
    1,
);
/// An item under [`LINKS`] that links the page of `Hidden page`.
pub const HIDDEN_CHILD: Item = item(203, "Készülő", Target::Page(HIDDEN), Some(201), 2);
/// An item under [`LINKS`] that links a visible page, unlike
/// [`HIDDEN_CHILD`].
pub const SHOWN_CHILD: Item = item(204, "Látható", Target::Page(VISIBLE), Some(201), 3);
/// A live item under [`LINKS`] like [`TRASHED_CHILD`], but not in the trash.
pub const LIVE_CHILD: Item = item(205, "Élő", Target::Internal("/search"), Some(201), 0);
/// A root in the trash, with [`ORPHAN`] under it.
pub const TRASHED_ROOT: Item = item(206, "Törölt csoport", Target::Page(VISIBLE), None, 3);
/// The live item under [`TRASHED_ROOT`].
pub const ORPHAN: Item = item(207, "Árva", Target::Internal("/archive"), Some(206), 0);

/// Writes `item`, and its twin unless it is in the trash itself.
///
/// - `writer`: the fixtures' writer.
/// - `item`: the row.
/// - `trashed`: whether it is in the trash.
async fn write_item(
    writer: &mut FixtureWriter<'_>,
    item: Item,
    trashed: bool,
) -> Result<(), DbErr> {
    let (kind, page_id, link) = match item.target {
        Target::Page(id) => (MenuItemKind::PageLink, Some(id), None),
        Target::Internal(link) => (MenuItemKind::InternalLink, None, Some(link)),
        Target::External(link) => (MenuItemKind::ExternalLink, None, Some(link)),
    };
    let mut row = menu_items::ActiveModel {
        id: Set(item.id),
        name: Set(item.name.to_owned()),
        kind: Set(kind.as_str().to_owned()),
        page_id: Set(page_id),
        link: Set(link.map(str::to_owned)),
        parent_id: Set(item.parent),
        position: Set(item.position),
        ..Default::default()
    };
    if trashed {
        row.deleted_at = Set(Some(twin_deleted_at().fixed_offset()));
    }
    row.insert(writer.db()).await?;
    if !trashed {
        writer.twin("menu_items", item.id).await?;
    }
    Ok(())
}

/// `Menu tree`: two roots with the three kinds of item under them, in an
/// order that is not the order of the ids.
///
/// - `writer`: the fixtures' writer.
pub fn load_menu_tree<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        for item in [INFORMATION, SCHOOL, OPEN_DAYS, STAFF, JOURNAL] {
            write_item(writer, item, false).await?;
        }
        Ok(())
    })
}

/// `Menu edge cases`: the items that the menu leaves out, beside items that
/// it shows.
///
/// - `writer`: the fixtures' writer.
pub fn load_menu_edge_cases<'w>(writer: &'w mut FixtureWriter<'_>) -> LoadFuture<'w> {
    Box::pin(async move {
        for (item, trashed) in [
            (LINKS, false),
            (TRASHED_CHILD, true),
            (HIDDEN_CHILD, false),
            (SHOWN_CHILD, false),
            (LIVE_CHILD, false),
            (TRASHED_ROOT, true),
            (ORPHAN, false),
        ] {
            write_item(writer, item, trashed).await?;
        }
        Ok(())
    })
}
