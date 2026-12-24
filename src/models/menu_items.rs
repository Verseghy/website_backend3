//! The menu items of the „Információk menü”, „menüpontok” (ADR 0018 §3;
//! parity MENU-01 to MENU-03), on top of the generated `menu_items` entity:
//! the live-row finders that every read of menu items goes through (ADR 0011
//! §3), the create and the edit of a menu item, which write it under the
//! safety net (ADR 0011 §7), its move, among its siblings or to another
//! parent, and the three steps of its trash (ADR 0011 §6, ADR 0018 §3.3).
//!
//! A menu item in the trash has `deleted_at` set. [`Model::find_live`] is the
//! one place that leaves such rows out, and every live finder starts from it.
//! The admin reads [`MenuItemRow`], which adds what the list shows of the
//! item's target and parent: the linked page's title and whether the public
//! menu leaves the item out because that page is hidden (ADR 0018 §3.5), and
//! the menücsoport's name, one page of the list at a time or, for the tree
//! screen, every live item in the menu's order ([`Model::live_tree`], ADR
//! 0018 §3.4). The public API reads every live item with the slug of its page,
//! while the public API shows that page, in one query
//! ([`Model::live_public_menu`]; public-api.md §7.11), and
//! `crate::domain::public_menu` makes the menu of them. The history routes and
//! the global trash read an item's revisions, entries and label through its
//! [`Trashable`] impl (recipes 13 and 14 of the project skill).
//! [`Model::find_trashed`] is the opposite of [`Model::find_live`], for the
//! steps of the trash and the list's trash filter
//! ([`Model::list_trashed_page`], ADR 0011 §8). [`Model::stored_names`] is no
//! live finder: it reads the names of items in the trash too, the
//! parents that a move's entry names, which the history shows by their last
//! name (ADR 0098).
//!
//! **The writes** ([`Model::create`], [`ActiveModel::edit`]) take the
//! transaction, the actor and a checked
//! [`crate::domain::menu::MenuItemInput`], the only value they write besides
//! a create's parent, so a save sets the name, the kind and the target and
//! nothing else (parity SHR-10). Each writes the row, then the item's next
//! revision ([`MenuItemRevision`], built from the stored row) and the
//! `create` or `update` entry (`revert` for an edit that was loaded from an
//! earlier revision) that names it, through `revisions::record_save`, in the
//! caller's transaction (ADR 0011 §4, §5, §7). The entries carry the name: a
//! menu item is content (ADR 0011 §5).
//!
//! **The records a save names** are checked against the stored rows, in the
//! order of the menu form, with the pure rules of `crate::domain::menu`: the
//! page of a `page_link` must be live, a hidden one included
//! ([`menu::check_linked_page`]), and is locked `FOR SHARE` until the save
//! commits, as a post locks its author, so a move to the trash waits instead
//! of leaving a live item that links a trashed page. The parent of a create
//! must be live and keep the item within the menu's two levels
//! ([`menu::check_parent`]). A refused page is a [`FieldError`] on `page_id`
//! and a refused parent a [`MenuParentError`] ([`refused_parent`]), both
//! inside [`ModelError::Any`].
//!
//! **A create appends the item last** among the live items of its parent:
//! its `position` is one more than theirs, 0 for the first (ADR 0018 §3.3).
//! Two creates under the same parent at the same moment would read the same
//! last position, and the second insert would fail against the sibling index
//! (`menu_items_live_sibling_position`); a top-level create has no parent
//! row to lock against that. So a create first takes `LOCK TABLE menu_items
//! IN SHARE ROW EXCLUSIVE MODE`: it lets every read through, waits for the
//! writes of menu items in progress, and keeps the next ones, the other
//! creates among them, waiting until the create commits. The menu has a few
//! dozen rows and changes a few times a year, so the wait is short. The lock
//! also keeps the parent and its depth as read until the commit. The create
//! takes no row lock on a menu item before its insert, so an edit that holds
//! its item's row lock and waits for the table lock never waits in a cycle.
//!
//! **An edit never moves an item** (ADR 0018 §3.3): `parent_id` and
//! `position` stay as stored. Only [`ActiveModel::move_to`] changes them,
//! and the trash's delete and restore change `position`.
//!
//! **A create and an edit run at `READ COMMITTED`** ([`begin_write`]),
//! whatever the server's default: the `FOR SHARE` of the linked page waits
//! for a step of the page's trash that holds the page, and under `READ
//! COMMITTED` it then reads the page as that step left it, a page in the
//! trash being refused at its field; under `REPEATABLE READ` the wait would
//! end in a serialization error, a `500`.
//!
//! **A move puts an item at an index among the live items of a parent**
//! (ADR 0018 §3.3; parity MENU-03): of its own parent, which reorders it
//! among its siblings, or of another one, to which it takes the items under
//! it. Each list that the move touches gets the positions `0..n-1` in its
//! new order, the item at the requested index, clamped, in two steps
//! (`crate::domain::tree` says why), and one `reorder` entry names the item.
//! The move's transaction ([`begin_move`]) runs at `READ COMMITTED`. Which
//! way a move goes, the model reads from the item's stored parent, without a
//! lock first and then under the lock of that way.
//!
//! **Among its siblings**, a move first locks the live siblings `FOR NO KEY
//! UPDATE`, in the order of their ids (ADR 0080 §1, which amends the lock of
//! ADR 0018 §3.3):
//!
//! - **Two moves** of the same list wait for each other: the second reads
//!   the positions that the first committed, because under `READ
//!   COMMITTED` a row lock that waited returns the row's newest version.
//!   Under `REPEATABLE READ` the second would fail with a serialization
//!   error instead, so the move sets the level itself, as a new page does.
//!   Both lock in the order of the ids, so they never wait in a cycle.
//! - **An edit** locks only its own row (`stale_save`), so it waits for a
//!   move or a move waits for it, never both.
//! - **A create** holds [`CREATE_LOCK`], which a move's `UPDATE` waits for,
//!   and its insert takes the parent's row `FOR KEY SHARE` for the foreign
//!   key. `FOR NO KEY UPDATE`, the lock that the move's own `UPDATE` takes,
//!   lets that through, where the `FOR UPDATE` that ADR 0018 §3.3 named
//!   would not: a move of the top level would hold the parent of a new
//!   item that waits for it, while the move waits for the create's table
//!   lock. A create that commits while a move waits adds its item after the
//!   move's list, at a position above it, so the positions stay unique.
//! - The move takes no table lock: an edit that holds its row and waits for
//!   that lock with its `UPDATE` would wait for the move, and the move for
//!   the edit's row.
//! - **An item that left the list** between the move's first read and its
//!   lock, because a move to another parent took it, is not in the locked
//!   list. The move then gives the list's locks back (it took them after a
//!   savepoint, and rolls back to it) and goes to the parent that the
//!   request names, as a move to another parent, which reads the item again
//!   under its own lock: the request says where the item goes, and that is
//!   where it goes.
//!
//! **To another parent**, a move checks the whole menu (ADR 0018 §3.2): the
//! new parent must be live, must be neither the item nor one of the items
//! under it, and must keep the item and the items under it within
//! [`MENU_MAX_DEPTH`] levels (`crate::domain::tree::plan_tree_move`; a
//! refusal is a [`MenuMoveError`], [`refused_move`]). Those rules read more
//! than the two lists that the move renumbers, so the move first takes
//! [`PARENT_CHANGE_LOCK`], `LOCK TABLE menu_items IN EXCLUSIVE MODE`, and
//! only then reads every live item, the read that it plans with (ADR 0090
//! §1, which extends ADR 0080 §1 to this move):
//!
//! - **Plain reads go on**: the lists, the tree and the forms read as
//!   before. **Every other writer of menu items waits** until the move
//!   commits, and the move waits for those that are under way: another move
//!   to another parent, so that two of them never take two subtrees deeper
//!   than the cap together; a move among siblings, whose list the move may
//!   add an item to or take one from; a create, whose parent's depth and
//!   next position must still hold when it commits; an edit; and the
//!   foreign key check of a page's purge; and every step of the trash, which
//!   takes the same lock (below).
//! - Under `READ COMMITTED` the read after the lock sees everything that
//!   they committed, so the move plans with the menu as it stands.
//! - **No deadlock**: before the lock the move holds nothing on the table
//!   but its first, plain read's lock, which no writer waits for. A writer
//!   that already holds a lock on the table, as an edit holds its row or a
//!   create its own table lock, gets the next lock it asks for before the
//!   waiting move (PostgreSQL's lock queue lets a waiter that holds a lock
//!   in conflict with an earlier waiter's request go first), so it runs to
//!   its commit, and then the move goes on. Under the lock, no other
//!   transaction holds a row of the table, so the move's own writes never
//!   wait.
//!
//! **History.** A move is no content update (ADR 0080 §2, an exception to
//! ADR 0011 §2 and §4): it changes the place of an item, which no revision
//! holds (the snapshot has the properties only), so it writes no revision
//! and leaves `updated_at` and `updated_by` as they are: the version that an
//! open form states (ADR 0064) still matches, as after a new preview token
//! (ADR 0068). A move to another parent does the same (ADR 0090 §2; research:
//! DECISIONS R61 (D277)), and its entry names the old and the new parent in
//! its `details`, `null` for the top level
//! ([`crate::domain::menu::move_entry_details`]), where a move among the
//! siblings writes none. The items that move with the item get no entry of
//! their own, and a move that leaves every place as stored writes nothing.
//!
//! **The trash** ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
//! [`ActiveModel::purge`]) is the shared convention of `super::trash`, with
//! the menu's own rules (ADR 0011 §3, §6, ADR 0018 §3.3; parity MENU-01):
//!
//! - **A delete** is refused while live items are under the item
//!   ([`ChildrenInTheWay`], `menu.has_children`), and closes the gap that
//!   the item leaves: the live items after it in its list move up by one, in
//!   the two steps of a move, with no entry and no revision of their own, so
//!   the positions stay `0..n-1` and „Fel” and „Le” move an item by one
//!   place. Their `updated_at`, `updated_by` and version stay as they were,
//!   as after a move: an exception to ADR 0011 §2 and §4 that ADR 0099 §5
//!   records (research: DECISIONS R65 (D300)), as ADR 0082 does for the
//!   partner banners. The item keeps its stored position, which no live
//!   item's index counts.
//! - **A restore** brings the item back under the parent that it kept, last
//!   among the live items there (`position` set in the step's own
//!   statement), and is refused while that parent is in the trash, while the
//!   parent has moved under another item meanwhile, so that the item would
//!   be on a third level (ADR 0090 "Follow-up work"), or while the page that
//!   it links is in the trash, which it locks `FOR SHARE` first, as a save
//!   does ([`RestoreRefused`], [`check_restore`]).
//! - **A purge** is refused while any item is under the item, one in the
//!   trash included ([`ChildrenInTheWay`], `menu.has_any_children`): the
//!   foreign key `parent_id` is `ON DELETE RESTRICT`, and a restored item
//!   would hang under nothing. It removes the row and its revisions; a menu
//!   item owns no file.
//! - **Every step takes [`PARENT_CHANGE_LOCK`]** before it reads the menu,
//!   at `READ COMMITTED` ([`begin_write`]), as a move to another parent does
//!   (ADR 0090 §1; ADR 0099 §4 records the steps' locks): a
//!   delete and a restore change the positions of a list
//!   and a restore reads the parent's depth, so no move, create, edit or
//!   other step may run between their read and their write, and none does
//!   under that lock. The step then reads the item again: a step that waited
//!   for another one of the same item finds it on the other side of the
//!   trash, `ModelError::EntityNotFound`. The deadlock argument of a move to
//!   another parent holds for them too: before the lock they hold nothing on
//!   the table but a plain read's lock, and the only row lock that one takes
//!   under it, a restore's `FOR SHARE` of its page, waits for a step of the
//!   page's trash, which takes no lock on the table that conflicts with the
//!   menu's (its reads of the items are plain reads, and a page's purge
//!   never reaches its foreign key check while an item, the restored one
//!   included, links the page).
//!
//! **The items that link a page** come from one query,
//! [`Model::page_links`], for everything that a page asks of the menu (ADR
//! 0011 §3, §6, ADR 0018 §2.5): the live ones refuse the page's delete, are
//! named by the warning before it is hidden and make the pages list's
//! „Menüpont”, and every one, a trashed one included, refuses its purge.
//! [`Model::linking_page`] reads them for one page as a refusal names them,
//! and [`Model::under_page_links`] the live items under the live ones, which
//! leave the public menu with them while the page is hidden (§3.5), so the
//! warning names those too.
//!
//! **The audit columns** (ADR 0011 §2): `created_by` and `updated_by` are the
//! actor's user id, NULL for the system; the instants are PostgreSQL's: an
//! insert leaves `created_at` and `updated_at` to their `CURRENT_TIMESTAMP`
//! defaults, and an edit sets `updated_at` to `Expr::current_timestamp()`, so
//! the row, its revision and its entry carry one instant, the start of the
//! transaction.

use std::collections::{BTreeMap, BTreeSet};

use loco_rs::prelude::*;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, FromQueryResult, IntoSimpleExpr, IsolationLevel,
    JoinType, Order, QueryOrder, QuerySelect, QueryTrait, RelationTrait, Select, TransactionTrait,
    sea_query::{Alias, CaseStatement, LockType, NullOrdering},
};

pub use super::_entities::menu_items::{ActiveModel, Column, Entity, Model, Relation};
use super::{
    _entities::pages,
    activity_log::{self, EntityRef, Entry},
    list_page::{self, Page},
    revisions::{self, Save},
    stale_save::Versioned,
    trash::{self, Deletion, Trashable},
};
use crate::domain::{
    activity::{Action, Actor},
    input::FieldError,
    list_query::ListQuery,
    menu::{
        self, LinkedPage, MENU_MAX_DEPTH, MenuItemInput, MenuItemRevision, MenuMoveError,
        MenuParentError, MenuRestoreError, ParentItem,
    },
    public_menu::StoredItem,
    revision::{Reason, RevisionSnapshot},
    trash::{Dependents, MAX_NAMED_DEPENDENTS},
    tree::{self, Node, PositionChange, Sibling, TreeMoveError, TreeMovePlan},
};

/// The `menu_items` entity, under the name Loco's generated models use.
pub type MenuItems = Entity;

/// The name under which the admin reads join `menu_items` once more, for the
/// parent's name: the list spec names its column `parents.name`
/// (`crate::domain::menu::LIST`).
pub const PARENTS_ALIAS: &str = "parents";

/// The name of the visible pages that [`Model::live_public_menu`] joins.
const VISIBLE_PAGES_ALIAS: &str = "visible_pages";

/// The statement that serialises the creates of menu items (the module
/// documentation says why).
const CREATE_LOCK: &str = "LOCK TABLE menu_items IN SHARE ROW EXCLUSIVE MODE";

/// The statement that a move to another parent and every step of the trash
/// take before they read the menu: every other writer of menu items waits,
/// plain reads go on (the module documentation says why).
const PARENT_CHANGE_LOCK: &str = "LOCK TABLE menu_items IN EXCLUSIVE MODE";

/// Whether the public menu leaves the item out because of its page: the page
/// is hidden or in the trash (ADR 0018 §3.5). `false` for an item without a
/// page. The joined `pages` table is the list's own (`pages.title` in the
/// list spec), so its name is fixed here.
const PAGE_HIDDEN_SQL: &str =
    r#"COALESCE(NOT "pages"."published" OR "pages"."deleted_at" IS NOT NULL, FALSE)"#;

/// A menu item as the admin list and the menu form show it (ADR 0018 §3):
/// its columns, with what the list shows of its page and its parent.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct MenuItemRow {
    /// `menu_items.id`.
    pub id: i64,
    /// `menu_items.name`.
    pub name: String,
    /// `menu_items.kind`, one of `crate::domain::menu::MenuItemKind`'s.
    pub kind: String,
    /// `menu_items.page_id`; `None` for a link.
    pub page_id: Option<i64>,
    /// The linked page's title; `None` for a link.
    pub page_title: Option<String>,
    /// Whether the linked page is hidden or in the trash; `false` for a link.
    pub page_hidden: bool,
    /// `menu_items.link`; `None` for a page link.
    pub link: Option<String>,
    /// `menu_items.parent_id`; `None` for a top-level item.
    pub parent_id: Option<i64>,
    /// The parent's name; `None` for a top-level item.
    pub parent_name: Option<String>,
    /// `menu_items.position`.
    pub position: i32,
    /// `menu_items.updated_at`, also the version that an update states (ADR
    /// 0064).
    pub updated_at: DateTimeWithTimeZone,
}

/// A row of [`Model::live_public_menu`], read by the names of its columns.
/// It exists beside [`StoredItem`], which says what each value is, because
/// `crate::domain` knows nothing of the database (ADR 0008).
#[derive(FromQueryResult)]
struct PublicMenuRow {
    id: i64,
    name: String,
    kind: String,
    link: Option<String>,
    parent_id: Option<i64>,
    position: i32,
    page_slug: Option<String>,
}

impl From<PublicMenuRow> for StoredItem {
    /// The row as the rules of the public menu read it.
    ///
    /// - `row`: the row.
    fn from(row: PublicMenuRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            kind: row.kind,
            link: row.link,
            parent_id: row.parent_id,
            position: row.position,
            page_slug: row.page_slug,
        }
    }
}

/// Which menu items count when a page asks which items link it
/// ([`Model::page_links`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageLinkScope {
    /// The items that are not in the trash: those that keep the page from
    /// the trash (ADR 0018 §2.5), that the public menu leaves out while the
    /// page is hidden (§3.5) and that the pages list's „Menüpont” shows.
    Live,
    /// Every item, one in the trash included: those that keep the page from
    /// being deleted for good (ADR 0011 §6), because a restored item would
    /// link it again.
    Any,
}

/// A row of the list of the trash: the [`MenuItemRow`] and who deleted it
/// when.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
struct TrashedMenuItemRow {
    /// The item's columns, read under their own names.
    #[sea_orm(nested)]
    item: MenuItemRow,
    /// `menu_items.deleted_at`, set for every item in the trash.
    deleted_at: DateTimeWithTimeZone,
    /// `menu_items.deleted_by`; NULL for the system.
    deleted_by: Option<i64>,
}

/// The refusal of a delete of a menu item while live items are under it,
/// and of a purge while any item is, one in the trash included (ADR 0011 §3,
/// §6, ADR 0018 §3.3). [`children_in_the_way`] reads it from the error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{} menu items are under the menu item", items.total)]
pub struct ChildrenInTheWay {
    /// The items under it, the newest first: the live ones for a delete,
    /// and those in the trash too for a purge.
    pub items: Dependents,
}

/// The [`ChildrenInTheWay`] inside `error`, if a delete or a purge was
/// refused for the items under the item.
///
/// - `error`: the error of [`ActiveModel::move_to_trash`] or
///   [`ActiveModel::purge`].
///
/// `None` for every other error.
#[must_use]
pub fn children_in_the_way(error: &ModelError) -> Option<&ChildrenInTheWay> {
    match error {
        ModelError::Any(source) => source.downcast_ref(),
        _ => None,
    }
}

/// The refusal of a restore of a menu item (ADR 0011 §3): why, and the name
/// of the row in the way, which the message shows.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason} ({name})")]
pub struct RestoreRefused {
    /// Why: the parent in the trash, the parent too deep, or the page in the
    /// trash; never [`MenuRestoreError::Defect`], which is no refusal.
    pub reason: MenuRestoreError,
    /// The parent's name for the first two, the page's title for the third.
    pub name: String,
}

/// The [`RestoreRefused`] inside `error`, if a restore was refused.
///
/// - `error`: the error of [`ActiveModel::restore`].
///
/// `None` for every other error.
#[must_use]
pub fn refused_restore(error: &ModelError) -> Option<&RestoreRefused> {
    match error {
        ModelError::Any(source) => source.downcast_ref(),
        _ => None,
    }
}

/// The history and the trash of a menu item read like any other's
/// (`controllers::admin::history`, `controllers::admin::trash`; recipes 13
/// and 14 of the project skill): the handlers find the record, its revisions
/// and its label through this trait. Nothing else keeps an item with a
/// `deleted_at` out of the trash, so the trash condition is the default.
impl Trashable for Entity {
    type Snapshot = MenuItemRevision;

    /// The item's name: a menu item is content, not a person (ADR 0011 §5).
    ///
    /// - `record`: the stored item.
    fn entry_label(record: &Model) -> Option<String> {
        Some(record.name.clone())
    }

    fn label_expr() -> Option<Expr> {
        Some(Column::Name.into_simple_expr())
    }
}

/// Every update of a menu item states the version that it is based on (ADR
/// 0064).
impl Versioned for Entity {
    fn live_rows() -> sea_orm::Select<Self> {
        Model::find_live()
    }

    fn id_column() -> Column {
        Column::Id
    }

    fn updated_at_column() -> Column {
        Column::UpdatedAt
    }
}

/// Why [`ActiveModel::edit`] or [`ActiveModel::move_to`] refused a menu item
/// before it wrote anything. A programming error of the caller, never of the
/// request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditMenuItemError {
    /// The active model has no `id`, so no row can be addressed.
    #[error(
        "a write of a menu item needs its id: build the active model from a stored row \
         (`into_active_model`)"
    )]
    NoId,
}

/// The [`MenuMoveError`] inside `error`, if a move was refused for the
/// parent that it named: missing or in the trash, a cycle, or too deep.
///
/// - `error`: the error of [`ActiveModel::move_to`].
///
/// `None` for every other error.
#[must_use]
pub fn refused_move(error: &ModelError) -> Option<MenuMoveError> {
    match error {
        ModelError::Any(source) => source.downcast_ref().copied(),
        _ => None,
    }
}

/// Begins the transaction of a move ([`ActiveModel::move_to`]) under `READ
/// COMMITTED`, whatever the `default_transaction_isolation` of the server,
/// the database or the role.
///
/// - `db`: the application's pool.
///
/// A move that waited for another move's row locks must go on with the
/// positions that the other one committed, and a move to another parent
/// must read the menu as it stands once its table lock is granted; only
/// `READ COMMITTED` hands a waiting row lock the row's newest version and
/// takes a new snapshot for the read after a lock (the module
/// documentation). sea-orm sets the level right after `BEGIN`, before any
/// query, as PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_move(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    begin_write(db).await
}

/// Begins the transaction of every other write of menu items under `READ
/// COMMITTED`, whatever the `default_transaction_isolation` of the server,
/// the database or the role: a create and an edit ([`Model::create`],
/// [`ActiveModel::edit`]) and each step of the trash
/// ([`ActiveModel::move_to_trash`], [`ActiveModel::restore`],
/// [`ActiveModel::purge`]).
///
/// - `db`: the application's pool.
///
/// Each of them waits for a lock and must then read what the transaction
/// that held it committed: a save the page that it links, which a step of
/// the page's trash may hold, and a step of the trash the menu once its table
/// lock is granted (the module documentation). Only `READ COMMITTED` takes a
/// new snapshot for each statement and hands a waiting row lock the row's
/// newest version; under `REPEATABLE READ` the wait ends in a serialization
/// error. sea-orm sets the level right after `BEGIN`, before any query, as
/// PostgreSQL requires.
///
/// # Errors
///
/// A database error when the transaction cannot begin.
pub async fn begin_write(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(Some(IsolationLevel::ReadCommitted), None)
        .await
}

/// The id of the stored row that `model` was built from.
///
/// - `model`: the active model of a step of the trash.
///
/// # Errors
///
/// [`ModelError::Any`] with [`EditMenuItemError::NoId`] when it has none,
/// before any query.
fn stored_id(model: &ActiveModel) -> ModelResult<i64> {
    match model.id {
        ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
        ActiveValue::NotSet => Err(ModelError::wrap(EditMenuItemError::NoId)),
    }
}

/// Takes [`PARENT_CHANGE_LOCK`], which `txn` holds until it ends (the module
/// documentation says why).
///
/// - `txn`: a move's or a trash step's transaction, which holds no row of
///   the table yet.
///
/// # Errors
///
/// A database error.
async fn lock_menu(txn: &DatabaseTransaction) -> ModelResult<()> {
    txn.execute_unprepared(PARENT_CHANGE_LOCK).await?;
    Ok(())
}

/// The live items under `parent_id`, locked `FOR NO KEY UPDATE` until the
/// transaction ends, or until it rolls back to a savepoint taken before, in
/// the order of their ids (the module documentation says why both).
///
/// - `txn`: the move's transaction ([`begin_move`]), or a savepoint in it.
/// - `parent_id`: the parent, `None` for the top level.
///
/// # Errors
///
/// A database error.
async fn lock_live_children(
    txn: &DatabaseTransaction,
    parent_id: Option<i64>,
) -> ModelResult<Vec<Model>> {
    let children = match parent_id {
        Some(parent_id) => Column::ParentId.eq(parent_id),
        None => Column::ParentId.is_null(),
    };
    Ok(Model::find_live()
        .filter(children)
        .order_by_asc(Column::Id)
        .lock(LockType::NoKeyUpdate)
        .all(txn)
        .await?)
}

/// Every live menu item, read under [`PARENT_CHANGE_LOCK`], which `txn`
/// takes first and holds until it ends (the module documentation says why).
///
/// - `txn`: the move's transaction ([`begin_move`]), which holds no row of
///   the table yet.
///
/// # Errors
///
/// A database error.
async fn lock_live_menu(txn: &DatabaseTransaction) -> ModelResult<Vec<Model>> {
    lock_menu(txn).await?;
    Ok(Model::find_live().order_by_asc(Column::Id).all(txn).await?)
}

/// The place of `item` in the tree: its id, its parent and its position.
///
/// - `item`: a stored menu item.
const fn node(item: &Model) -> Node<i64> {
    Node {
        id: item.id,
        parent: item.parent_id,
        position: item.position,
    }
}

/// Plans the move of `item` to `index` under `parent_id` in `menu`, with the
/// menu's cap of [`MENU_MAX_DEPTH`] levels, and turns a refusal into the
/// model's error.
///
/// - `menu`: the live items that the move read under its lock: the item's
///   siblings for a move among them, every live item for a move to another
///   parent.
/// - `item`: the item, one of `menu`.
/// - `parent_id`: the parent that the request named, `None` for the top
///   level.
/// - `index`: the index that the request named.
///
/// # Errors
///
/// - [`ModelError::EntityNotFound`] when the item is not among `menu`;
/// - [`ModelError::Any`] with the [`MenuMoveError`] of a refused parent;
/// - [`ModelError::Message`] when the stored rows cannot take the move, a
///   defect that the sibling index and the moves' checks keep out.
fn plan_menu_move(
    menu: &[Model],
    item: i64,
    parent_id: Option<i64>,
    index: i64,
) -> ModelResult<TreeMovePlan<i64>> {
    let nodes: Vec<Node<i64>> = menu.iter().map(node).collect();
    tree::plan_tree_move(&nodes, item, parent_id, index, Some(MENU_MAX_DEPTH)).map_err(|error| {
        match (MenuMoveError::of_tree(&error), error) {
            (Some(refusal), _) => ModelError::wrap(refusal),
            (None, TreeMoveError::NotFound) => ModelError::EntityNotFound,
            (None, error) => ModelError::Message(format!(
                "the menu cannot take the move of item {item} under {parent_id:?}: {error}"
            )),
        }
    })
}

/// Writes one step of a move: each changed item's position becomes `value`
/// of its change, and in the second step the moved item's parent its new
/// one, in one `UPDATE` (`crate::domain::tree` says why two such steps
/// never meet the sibling index, whatever order PostgreSQL writes the rows
/// in).
///
/// - `txn`: the move's transaction, which holds the rows' locks.
/// - `changes`: the changes of the plan; not empty.
/// - `value`: the step's value of a change, its `temporary` or its `to`.
/// - `reparented`: the moved item and its new parent, in the second step of
///   a move to another parent; `None` otherwise.
///
/// `updated_at` and `updated_by` stay as they are (the module documentation
/// says why), and no save hook runs: `update_many` writes only these
/// columns.
///
/// # Errors
///
/// A database error, and [`ModelError::Message`] when the statement did not
/// write exactly the changed rows, which the locks keep live.
async fn write_step(
    txn: &DatabaseTransaction,
    changes: &[PositionChange<i64>],
    value: fn(&PositionChange<i64>) -> i32,
    reparented: Option<(i64, Option<i64>)>,
) -> ModelResult<()> {
    let position = changes.iter().fold(CaseStatement::new(), |case, change| {
        case.case(Column::Id.eq(change.id), value(change))
    });
    let mut update = Entity::update_many().col_expr(Column::Position, position.into());
    if let Some((item, parent_id)) = reparented {
        let parent = CaseStatement::new()
            .case(Column::Id.eq(item), Expr::value(parent_id))
            .finally(Expr::col(Column::ParentId));
        update = update.col_expr(Column::ParentId, parent.into());
    }
    let written = update
        .filter(Column::Id.is_in(changes.iter().map(|change| change.id)))
        .filter(Column::DeletedAt.is_null())
        .exec(txn)
        .await?
        .rows_affected;
    if usize::try_from(written).ok() == Some(changes.len()) {
        Ok(())
    } else {
        Err(ModelError::Message(format!(
            "a menu item move wrote {written} rows instead of {}",
            changes.len()
        )))
    }
}

/// Writes a planned move of `item` as `actor`: both steps and the `reorder`
/// entry, labelled with the item's name, and returns the stored item; a
/// plan without changes writes nothing and returns `item`. The entry of a
/// move to another parent names the old and the new parent in its `details`
/// ([`menu::move_entry_details`], ADR 0090 §2), that of a move among the
/// siblings holds none (ADR 0080 §2).
///
/// - `txn`: the move's transaction, which holds the locks of the move's way.
/// - `actor`: who moves it.
/// - `item`: the item, as read under the lock, so that its parent is the one
///   that the move took it from, also when another move changed it after
///   the editor's screen was drawn (ADR 0090, Q3).
/// - `plan`: the move's plan.
/// - `request_id`: Loco's request id, written on the entry.
///
/// # Errors
///
/// The errors of [`write_step`] and of [`activity_log::record`], among them
/// a refused entry.
async fn write_move(
    txn: &DatabaseTransaction,
    actor: Actor,
    item: Model,
    plan: &TreeMovePlan<i64>,
    request_id: Option<String>,
) -> ModelResult<Model> {
    if plan.changes.is_empty() {
        return Ok(item);
    }
    write_step(txn, &plan.changes, |change| change.temporary, None).await?;
    let reparented = plan.reparented.then_some((item.id, plan.parent));
    write_step(txn, &plan.changes, |change| change.to, reparented).await?;
    activity_log::record(
        txn,
        actor,
        Entry {
            entity: Some(EntityRef::record(MenuItemRevision::ENTITY_TYPE, item.id)),
            details: menu::move_entry_details(item.parent_id, plan.parent),
            label: Some(item.name),
            request_id,
            ..Entry::new(Action::Reorder)
        },
    )
    .await?;
    Model::find_live_by_id(txn, item.id).await
}

/// The [`MenuParentError`] inside `error`, if a save was refused for its
/// parent: the menu's counterpart of `revisions::refused_field`.
///
/// - `error`: the error of [`Model::create`].
///
/// `None` for every other error.
#[must_use]
pub fn refused_parent(error: &ModelError) -> Option<MenuParentError> {
    match error {
        ModelError::Any(source) => source.downcast_ref().copied(),
        _ => None,
    }
}

/// Checks the page that a save of `input` links, if it links one, and locks
/// its row `FOR SHARE` until `txn` ends (the module documentation says why).
///
/// - `txn`: the save's transaction.
/// - `input`: the checked properties.
///
/// # Errors
///
/// [`ModelError::Any`] with a [`FieldError`] on `page_id` when the page is
/// missing or in the trash ([`menu::check_linked_page`]), and
/// [`ModelError::DbErr`] when the query fails.
async fn check_page(txn: &DatabaseTransaction, input: &MenuItemInput) -> ModelResult<()> {
    let Some(page_id) = input.target().page_id() else {
        return Ok(());
    };
    // The trashed page is read too, and locked, so the rule, not the query,
    // tells it from a missing one.
    let page = pages::Entity::find_by_id(page_id)
        .select_only()
        .columns([pages::Column::DeletedAt, pages::Column::Published])
        .lock_shared()
        .into_tuple::<(Option<DateTimeWithTimeZone>, bool)>()
        .one(txn)
        .await?
        .map(|(deleted_at, published)| LinkedPage {
            live: deleted_at.is_none(),
            published,
        });
    menu::check_linked_page(page)
        .map(|_visibility| ())
        .map_err(|error: FieldError| ModelError::wrap(error))
}

/// What a restore needs of the page that a trashed item links: whether it is
/// live and published, and its title for a refusal, read and locked `FOR
/// SHARE` until `txn` ends, as a save locks the page it links
/// ([`check_page`]), so that a delete of the page waits for the restore, or
/// the restore for the delete, and the second sees what the first did.
///
/// - `txn`: the restore's transaction, which holds [`PARENT_CHANGE_LOCK`].
/// - `page_id`: the item's page, `None` for a link.
///
/// `None` for an item without a page. The foreign key `page_id` is `ON
/// DELETE RESTRICT`, so the page of an item, a trashed one included, is
/// always there.
///
/// # Errors
///
/// A database error, and [`ModelError::Message`] when no page has the id,
/// which the foreign key keeps out.
async fn lock_linked_page(
    txn: &DatabaseTransaction,
    page_id: Option<i64>,
) -> ModelResult<Option<(LinkedPage, String)>> {
    let Some(page_id) = page_id else {
        return Ok(None);
    };
    let (deleted_at, published, title) = pages::Entity::find_by_id(page_id)
        .select_only()
        .columns([
            pages::Column::DeletedAt,
            pages::Column::Published,
            pages::Column::Title,
        ])
        .lock_shared()
        .into_tuple::<(Option<DateTimeWithTimeZone>, bool, String)>()
        .one(txn)
        .await?
        .ok_or_else(|| {
            ModelError::Message(format!(
                "page {page_id}, which a menu item links, is missing despite the foreign key"
            ))
        })?;
    let page = LinkedPage {
        live: deleted_at.is_none(),
        published,
    };
    Ok(Some((page, title)))
}

/// The name of menu item `id`, live or in the trash, for a refusal that
/// names it.
///
/// - `txn`: the step's transaction.
/// - `id`: the item's id; one that a foreign key of the menu names, so it is
///   there.
///
/// # Errors
///
/// A database error, and [`ModelError::Message`] when no item has the id.
async fn name_of(txn: &DatabaseTransaction, id: i64) -> ModelResult<String> {
    Entity::find_by_id(id)
        .select_only()
        .column(Column::Name)
        .into_tuple::<String>()
        .one(txn)
        .await?
        .ok_or_else(|| {
            ModelError::Message(format!(
                "menu item {id}, a parent of a menu item, is missing despite the foreign key"
            ))
        })
}

/// Writes the gap that `item` leaves in its list when it goes to the trash:
/// the other live items of its parent get the positions `0..n-1` in their
/// stored order, in the two steps of a move ([`write_step`]).
///
/// - `txn`: the delete's transaction, which holds [`PARENT_CHANGE_LOCK`].
/// - `menu`: the live items as the delete read them under that lock, the
///   item among them.
/// - `item`: the item that goes to the trash.
///
/// # Errors
///
/// [`ModelError::Message`] when the stored positions cannot be renumbered
/// (`crate::domain::tree::renumber`), a defect that the sibling index and
/// the writes keep out, and the errors of [`write_step`].
async fn close_gap(txn: &DatabaseTransaction, menu: &[Model], item: &Model) -> ModelResult<()> {
    let others: Vec<Sibling<i64>> = menu
        .iter()
        .filter(|row| row.parent_id == item.parent_id && row.id != item.id)
        .map(|row| Sibling {
            id: row.id,
            position: row.position,
        })
        .collect();
    let changes = tree::renumber(&others, &tree::sibling_order(&others)).map_err(|error| {
        ModelError::Message(format!(
            "the menu items beside item {} cannot be renumbered: {error}",
            item.id
        ))
    })?;
    if changes.is_empty() {
        return Ok(());
    }
    write_step(txn, &changes, |change| change.temporary, None).await?;
    write_step(txn, &changes, |change| change.to, None).await
}

/// What [`menu::check_parent`] needs of the menu item `id`: whether it is
/// live, and its depth, counted up its ancestors; `None` when no item has
/// the id.
///
/// - `txn`: the create's transaction, which holds [`CREATE_LOCK`], so no
///   parent changes until it commits.
/// - `id`: the requested parent's id.
///
/// The count stops above [`MENU_MAX_DEPTH`], because any depth from there is
/// refused alike; that also ends it on a cycle of legacy rows, which the
/// import refuses (ADR 0018 §3.6).
///
/// # Errors
///
/// A database error.
async fn parent_item(txn: &DatabaseTransaction, id: i64) -> ModelResult<Option<ParentItem>> {
    let Some(parent) = Entity::find_by_id(id).one(txn).await? else {
        return Ok(None);
    };
    let mut depth = 1;
    let mut next = parent.parent_id;
    while let Some(ancestor) = next {
        depth += 1;
        if depth > MENU_MAX_DEPTH {
            break;
        }
        next = Entity::find_by_id(ancestor)
            .select_only()
            .column(Column::ParentId)
            .into_tuple::<Option<i64>>()
            .one(txn)
            .await?
            .flatten();
    }
    Ok(Some(ParentItem {
        id,
        live: parent.deleted_at.is_none(),
        depth,
    }))
}

/// The position of a new last item under `parent_id`: one more than the
/// largest position among its live items, 0 for the first.
///
/// - `txn`: the create's transaction, which holds [`CREATE_LOCK`].
/// - `parent_id`: the parent, `None` for the top level.
///
/// The largest position, not the count, so a gap that a later slice's bug
/// left behind never makes the new item collide with a live one.
///
/// # Errors
///
/// A database error, and [`ModelError::Message`] when the largest position
/// is `i32::MAX`, which no menu of the site reaches.
async fn next_position(txn: &DatabaseTransaction, parent_id: Option<i64>) -> ModelResult<i32> {
    let siblings = match parent_id {
        Some(parent_id) => Column::ParentId.eq(parent_id),
        None => Column::ParentId.is_null(),
    };
    let last = Model::find_live()
        .select_only()
        .column_as(Column::Position.max(), "last")
        .filter(siblings)
        .into_tuple::<Option<i32>>()
        .one(txn)
        .await?
        .flatten();
    match last {
        None => Ok(0),
        Some(last) => last.checked_add(1).ok_or_else(|| {
            ModelError::Message(format!(
                "the menu item positions under {parent_id:?} reach {last}; no new item fits"
            ))
        }),
    }
}

/// Writes the revision and the entry of a stored menu item save
/// (`revisions::record_save`), labelled with the name (ADR 0011 §5).
///
/// - `txn`: the save's transaction.
/// - `actor`: who saves it.
/// - `item`: the item as stored by the save.
/// - `reason`: why it was saved.
/// - `revert_of`: the revision that an edit was loaded from, if any.
/// - `request_id`: Loco's request id; `None` outside a request.
///
/// # Errors
///
/// Every error of `revisions::record_save`.
async fn record_save(
    txn: &DatabaseTransaction,
    actor: Actor,
    item: &Model,
    reason: Reason,
    revert_of: Option<i32>,
    request_id: Option<String>,
) -> ModelResult<()> {
    let snapshot = item.revision_snapshot();
    revisions::record_save(
        txn,
        actor,
        Save {
            revert_of,
            label: Some(item.name.clone()),
            request_id,
            ..Save::new(item.id, reason, &snapshot)
        },
    )
    .await?;
    Ok(())
}

/// The menu items that `items` selects, as a refusal or a warning names
/// them: the names of the newest [`MAX_NAMED_DEPENDENTS`], by id, and the
/// number of all, in one statement.
///
/// - `db`: the connection or transaction to read with.
/// - `items`: the select of the items, with its filters and no columns
///   chosen yet.
///
/// # Errors
///
/// A database error.
async fn named<C>(db: &C, items: Select<Entity>) -> ModelResult<Dependents>
where
    C: ConnectionTrait,
{
    let rows: Vec<(String, i64)> = items
        .select_only()
        .column(Column::Name)
        // PostgreSQL counts the window before it applies the LIMIT, so each
        // row carries the number of all the items.
        .expr_as(Expr::cust("COUNT(*) OVER ()"), "total")
        .order_by_desc(Column::Id)
        .limit(MAX_NAMED_DEPENDENTS)
        .into_tuple()
        .all(db)
        .await?;
    let total = rows.first().map_or(0, |&(_, total)| total);
    Ok(Dependents {
        total,
        names: rows.into_iter().map(|(name, _)| name).collect(),
    })
}

/// The columns that a create and an edit both write from the checked
/// properties; the others stay unset.
///
/// - `actor`: who saves the item; its user id becomes `updated_by`.
/// - `input`: the checked properties, whose target sets `kind`, `page_id`
///   and `link` together, so the two shape CHECKs always hold.
fn saved_columns(actor: Actor, input: &MenuItemInput) -> ActiveModel {
    let target = input.target();
    ActiveModel {
        name: ActiveValue::Set(input.name().to_owned()),
        kind: ActiveValue::Set(target.kind().as_str().to_owned()),
        page_id: ActiveValue::Set(target.page_id()),
        link: ActiveValue::Set(target.link().map(str::to_owned)),
        updated_by: ActiveValue::Set(actor.user_id()),
        ..Default::default()
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    /// Saves the row unchanged.
    ///
    /// - `_db`: unused; the hook needs no query.
    /// - `_insert`: unused.
    ///
    /// Loco's generated hook stamps `updated_at` from the system time on an
    /// update. backend3 takes stored instants from PostgreSQL's clock
    /// (recipe 7 steps 5 and 6 of the project skill), and the write paths
    /// set the audit columns themselves (ADR 0011 §2, §7).
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// The select of every live menu item: the live-row helper of ADR 0011
    /// §3, which every other live finder of menu items starts from.
    #[must_use]
    pub fn find_live() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_null())
    }

    /// The select of the menu items that link a page, within `scope`: the one
    /// query of every check that a page makes of the menu (the module
    /// documentation), so that its refusals, its warning and its list column
    /// never disagree about which items link it.
    ///
    /// - `scope`: the live items only, or every item.
    ///
    /// A caller narrows it to one page with a filter on `page_id`
    /// ([`Model::linking_page`]), or reads its `page_id`s for every page at
    /// once (the pages list's join, `super::pages`).
    #[must_use]
    pub fn page_links(scope: PageLinkScope) -> Select<Entity> {
        let items = match scope {
            PageLinkScope::Live => Self::find_live(),
            PageLinkScope::Any => Entity::find(),
        };
        // `page_id` is set exactly for a `page_link`, which a CHECK of the
        // table holds (`menu_items_page_link_has_page`).
        items.filter(Column::PageId.is_not_null())
    }

    /// The menu items within `scope` that link the page `page_id`, as a
    /// refusal or a warning names them: the names of the newest
    /// [`MAX_NAMED_DEPENDENTS`], by id, and the number of all.
    ///
    /// - `db`: the connection or transaction to read with. A step of the
    ///   trash passes its transaction after it has locked the page's row, so
    ///   this statement sees the item of a save that the lock waited for.
    /// - `scope`: the live items only, or every item ([`Model::page_links`]).
    /// - `page_id`: the page's id.
    ///
    /// No item row is locked: a save that links the page holds the page's
    /// row `FOR SHARE` (`check_page`), so a step that locks it waits for
    /// that save instead.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn linking_page<C>(
        db: &C,
        scope: PageLinkScope,
        page_id: i64,
    ) -> ModelResult<Dependents>
    where
        C: ConnectionTrait,
    {
        let items = Self::page_links(scope).filter(Column::PageId.eq(page_id));
        named(db, items).await
    }

    /// The live menu items under the live items that link the page
    /// `page_id`, which do not link it themselves: the public menu leaves
    /// them out with the item above them while the page is hidden (ADR 0018
    /// §3.5), so the page form's warning names them too (§2.5), the newest
    /// [`MAX_NAMED_DEPENDENTS`] by id, and the number of all. It writes
    /// nothing.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `page_id`: the page's id.
    ///
    /// An item that links the page itself is one of
    /// [`Model::linking_page`]'s, so it is not counted twice. The items
    /// under an item are its children: the menu has [`MENU_MAX_DEPTH`],
    /// two, levels, so a child has none of its own (the assertion below
    /// stops the build if the cap ever rises, and this read with it).
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn under_page_links<C>(db: &C, page_id: i64) -> ModelResult<Dependents>
    where
        C: ConnectionTrait,
    {
        // Two levels: the children of an item are all the items under it.
        // A deeper menu needs a recursive read here.
        const _: () = assert!(MENU_MAX_DEPTH == 2, "read the whole subtree");

        let linking = Self::page_links(PageLinkScope::Live)
            .select_only()
            .column(Column::Id)
            .filter(Column::PageId.eq(page_id))
            .into_query();
        let items = Self::find_live()
            .filter(Column::ParentId.in_subquery(linking))
            .filter(
                Condition::any()
                    .add(Column::PageId.is_null())
                    .add(Column::PageId.ne(page_id)),
            );
        named(db, items).await
    }

    /// The select of every menu item in the trash: the opposite of
    /// [`Model::find_live`], for the steps of the trash and the list's trash
    /// filter.
    #[must_use]
    pub fn find_trashed() -> Select<Entity> {
        Entity::find().filter(Column::DeletedAt.is_not_null())
    }

    /// The select of every live menu item as a [`MenuItemRow`].
    fn find_live_rows() -> Select<Entity> {
        Self::rows_of(Self::find_live())
    }

    /// The menu items that `items` selects as [`MenuItemRow`]s: their
    /// columns, with the linked page left-joined as `pages` and the parent,
    /// live or in the trash, as [`PARENTS_ALIAS`], the names that the list
    /// spec's joined columns use.
    ///
    /// - `items`: the live items or those in the trash, with no column
    ///   chosen yet.
    fn rows_of(items: Select<Entity>) -> Select<Entity> {
        let parents = Alias::new(PARENTS_ALIAS);
        items
            .select_only()
            .columns([
                Column::Id,
                Column::Name,
                Column::Kind,
                Column::PageId,
                Column::Link,
                Column::ParentId,
                Column::Position,
                Column::UpdatedAt,
            ])
            .join(JoinType::LeftJoin, Relation::Pages.def())
            .column_as(pages::Column::Title, "page_title")
            .column_as(Expr::cust(PAGE_HIDDEN_SQL), "page_hidden")
            .join_as(JoinType::LeftJoin, Relation::SelfRef.def(), parents.clone())
            .column_as(Expr::col((parents, Column::Name)), "parent_name")
    }

    /// One page of the live menu items and their total, as a checked list
    /// request asks (the shared admin list contract,
    /// `crate::domain::list_query`; the request was checked against
    /// `crate::domain::menu::LIST`).
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]).
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn list_live_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<MenuItemRow>> {
        list_page::fetch_rows(db, Self::find_live_rows(), query).await
    }

    /// One page of the menu items in the trash and their total, each with
    /// when and by whom it was deleted: what the list answers for its trash
    /// filter, `trashed=true` (ADR 0011 §8), with the live list's sorts,
    /// search and filters.
    ///
    /// - `db`: the pool; the page and the total are read in one snapshot
    ///   ([`list_page::fetch_rows`]), the accounts' names after them.
    /// - `query`: the checked request.
    ///
    /// # Errors
    ///
    /// A database error, and the errors of `trash::with_deletions` for a
    /// `deleted_by` that names no account.
    pub async fn list_trashed_page(
        db: &DatabaseConnection,
        query: &ListQuery,
    ) -> ModelResult<Page<(MenuItemRow, Deletion)>> {
        let select = Self::rows_of(Self::find_trashed())
            .column(Column::DeletedAt)
            .column(Column::DeletedBy);
        let page = list_page::fetch_rows::<Entity, TrashedMenuItemRow>(db, select, query).await?;
        let rows = page
            .rows
            .into_iter()
            .map(|row| (row.item, row.deleted_at, row.deleted_by))
            .collect();
        Ok(Page {
            total: page.total,
            rows: trash::with_deletions(db, rows).await?,
        })
    }

    /// The menu item with `id` in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the item's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no item has the id or it is live;
    /// a database error otherwise.
    pub async fn find_trashed_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_trashed()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The menu item with `id` in the trash, as the list of the trash shows
    /// it, without who deleted it: the answer of a delete.
    ///
    /// - `db`: the connection or transaction to read with; a delete reads
    ///   its answer in its own transaction, before it commits.
    /// - `id`: the item's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no item has the id or it is live;
    /// a database error otherwise.
    pub async fn find_trashed_row_by_id<C>(db: &C, id: i64) -> ModelResult<MenuItemRow>
    where
        C: ConnectionTrait,
    {
        Self::rows_of(Self::find_trashed())
            .filter(Column::Id.eq(id))
            .into_model::<MenuItemRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// Every live menu item, as the tree of the „Információk menü” screen
    /// reads it (ADR 0018 §3.4): one query, the top level first, then each
    /// parent's items, each list in its `position` order, with the id as the
    /// tie-break (the sibling index keeps the positions of live items unique,
    /// so the id only makes the order total).
    ///
    /// The tree needs every item at once: a node shows whether it has
    /// children, and the screen expands the way to the selected one. The menu
    /// holds a few dozen items (§3.3), so the whole tree is one small answer,
    /// and the admin builds the nesting from `parent_id` itself, as it must
    /// for an item whose parent is not live.
    ///
    /// - `db`: the pool, or a move's transaction, which answers the tree as
    ///   the move left it; one statement, so one snapshot.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_tree<C>(db: &C) -> ModelResult<Vec<MenuItemRow>>
    where
        C: ConnectionTrait,
    {
        Ok(Self::find_live_rows()
            // `NULLS FIRST` puts the top level, which has no parent, before
            // every parent's items; PostgreSQL sorts NULL last by default.
            .order_by_with_nulls(Column::ParentId, Order::Asc, NullOrdering::First)
            .order_by_asc(Column::Position)
            .order_by_asc(Column::Id)
            .into_model::<MenuItemRow>()
            .all(db)
            .await?)
    }

    /// Every live menu item with what the public menu needs of it, in no
    /// particular order: `crate::domain::public_menu::public_menu` decides
    /// which of them the site shows, and in which order (public-api.md §7.11).
    ///
    /// One statement, so the items and the slugs are of one snapshot, and more
    /// items never mean more queries (backend2 sent one per item). The linked
    /// pages come from [`super::pages::Model::find_live_visible`], the start of
    /// every public read of pages, so the menu links exactly the pages that
    /// `GET /api/v1/pages/{slug}` answers (DEC-4b): the slug is `None` for an
    /// item whose page is hidden or in the trash.
    ///
    /// - `db`: the connection or transaction to read with.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn live_public_menu<C>(db: &C) -> ModelResult<Vec<StoredItem>>
    where
        C: ConnectionTrait,
    {
        // Here only, for `equals` on a joined column (`super::pages` says why).
        use sea_orm::sea_query::ExprTrait as _;

        let visible_pages = Alias::new(VISIBLE_PAGES_ALIAS);
        let visible = pages::Model::find_live_visible()
            .select_only()
            .columns([pages::Column::Id, pages::Column::Slug])
            .into_query();
        let mut select = Self::find_live()
            .select_only()
            .columns([
                Column::Id,
                Column::Name,
                Column::Kind,
                Column::Link,
                Column::ParentId,
                Column::Position,
            ])
            .column_as(
                Expr::col((visible_pages.clone(), pages::Column::Slug)),
                "page_slug",
            );
        // sea-orm joins entities and relations only; a derived table is
        // joined on the statement underneath.
        QueryTrait::query(&mut select).join_subquery(
            JoinType::LeftJoin,
            visible,
            visible_pages.clone(),
            Expr::col((visible_pages, pages::Column::Id)).equals((Entity, Column::PageId)),
        );
        let rows = select.into_model::<PublicMenuRow>().all(db).await?;
        Ok(rows.into_iter().map(StoredItem::from).collect())
    }

    /// The stored name of each menu item of `ids` that has a row, live or in
    /// the trash: what the activity log and the history show for the parents
    /// of a move to another parent (ADR 0098), the current name of a live
    /// item and the last name of a trashed one. An id whose item was deleted
    /// for good is not in the answer.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `ids`: the items' ids; none reads nothing.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn stored_names<C>(db: &C, ids: &BTreeSet<i64>) -> ModelResult<BTreeMap<i64, String>>
    where
        C: ConnectionTrait,
    {
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        // No live filter: a parent in the trash keeps the name it had.
        let names = Entity::find()
            .select_only()
            .columns([Column::Id, Column::Name])
            .filter(Column::Id.is_in(ids.iter().copied()))
            .into_tuple::<(i64, String)>()
            .all(db)
            .await?;
        Ok(names.into_iter().collect())
    }

    /// The live menu item with `id`.
    ///
    /// - `db`: the connection or transaction to read with.
    /// - `id`: the item's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no item has the id or it is in the
    /// trash, so a trashed item reads like a missing one; a database error
    /// otherwise.
    pub async fn find_live_by_id<C>(db: &C, id: i64) -> ModelResult<Self>
    where
        C: ConnectionTrait,
    {
        Self::find_live()
            .filter(Column::Id.eq(id))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The live menu item with `id`, as the list shows it.
    ///
    /// - `db`: the connection or transaction to read with; a save reads its
    ///   answer in its own transaction, before it commits.
    /// - `id`: the item's id.
    ///
    /// # Errors
    ///
    /// [`ModelError::EntityNotFound`] when no item has the id or it is in the
    /// trash; a database error otherwise.
    pub async fn find_live_row_by_id<C>(db: &C, id: i64) -> ModelResult<MenuItemRow>
    where
        C: ConnectionTrait,
    {
        Self::find_live_rows()
            .filter(Column::Id.eq(id))
            .into_model::<MenuItemRow>()
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// Creates a menu item as `actor`, last among the live items of
    /// `parent_id`: the row, then its revision 1 and its `create` entry, in
    /// `txn` (ADR 0011 §7), and returns the stored row.
    ///
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error. It takes [`CREATE_LOCK`] first.
    /// - `actor`: who creates it: the signed-in account ([`Actor::User`]),
    ///   whose id becomes `created_by` and `updated_by`, or [`Actor::System`],
    ///   which leaves both NULL (ADR 0011 §2).
    /// - `input`: the checked properties.
    /// - `parent_id`: the menücsoport to add the item to, as the request named
    ///   it, unchecked; `None` for the top level.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// `id`, `created_at` and `updated_at` come from the database: the
    /// identity and the `CURRENT_TIMESTAMP` defaults, the start of `txn`.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with a [`FieldError`] on `page_id` for a page
    ///   that is missing or in the trash, then with a [`MenuParentError`]
    ///   ([`refused_parent`]) for a parent that is missing, in the trash or
    ///   below the top level;
    /// - every error of `revisions::record_save`, among them a refused
    ///   activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn create(
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &MenuItemInput,
        parent_id: Option<i64>,
        request_id: Option<String>,
    ) -> ModelResult<Self> {
        txn.execute_unprepared(CREATE_LOCK).await?;
        check_page(txn, input).await?;
        if let Some(parent_id) = parent_id {
            let parent = parent_item(txn, parent_id).await?;
            menu::check_parent(None, parent).map_err(ModelError::wrap)?;
        }
        let item = ActiveModel {
            parent_id: ActiveValue::Set(parent_id),
            position: ActiveValue::Set(next_position(txn, parent_id).await?),
            created_by: ActiveValue::Set(actor.user_id()),
            ..saved_columns(actor, input)
        }
        .insert(txn)
        .await?;
        record_save(txn, actor, &item, Reason::Create, None, request_id).await?;
        Ok(item)
    }

    /// The item's revision snapshot: its properties as stored (ADR 0011 §4).
    #[must_use]
    pub fn revision_snapshot(&self) -> MenuItemRevision {
        MenuItemRevision {
            name: self.name.clone(),
            kind: self.kind.clone(),
            page_id: self.page_id,
            link: self.link.clone(),
        }
    }
}

impl ActiveModel {
    /// Saves `input` over this live menu item as `actor`: the row, then its
    /// next revision and the `update` entry (`revert` for a save that was
    /// loaded from an earlier revision) with the names of the fields that
    /// changed since the latest revision, in `txn` (ADR 0011 §7), and returns
    /// the stored row.
    ///
    /// - `self`: the item, from a stored row (`into_active_model`). Only its
    ///   `id` is read: the columns the edit writes come from `input`, so a
    ///   column set on `self` is never written (parity SHR-10).
    /// - `txn`: the save's transaction; the caller commits it, or rolls it
    ///   back on any error.
    /// - `actor`: who saves it; its user id becomes `updated_by`, NULL for
    ///   [`Actor::System`]. `created_at` and `created_by` stay as they are,
    ///   and so do `parent_id` and `position`: an edit never moves an item
    ///   (ADR 0018 §3.3).
    /// - `input`: the checked properties.
    /// - `revert_of`: the number of the revision that the editor loaded into
    ///   the form before this save, if any (ADR 0011 §4, "Revert"), as the
    ///   request gave it.
    /// - `request_id`: Loco's request id, written on the revision and the
    ///   entry; `None` outside a request.
    ///
    /// An item that was moved to the trash after the caller read it matches
    /// nothing. A save that changes nothing still writes a revision and an
    /// entry that lists no field: ADR 0011 §4 writes one revision per update.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditMenuItemError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::Any`] with a [`FieldError`] on `page_id` for a page
    ///   that is missing or in the trash;
    /// - [`ModelError::EntityNotFound`] when no live item has the id;
    /// - every error of `revisions::record_save`, among them a `revert_of`
    ///   that names no revision of the item (`revisions::unknown_revert_of`)
    ///   and a refused activity entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn edit(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        input: &MenuItemInput,
        revert_of: Option<i32>,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditMenuItemError::NoId)),
        };
        check_page(txn, input).await?;
        // The id addresses the row and is never part of the `SET` list.
        let item = Entity::update_many()
            .set(saved_columns(actor, input))
            .col_expr(Column::UpdatedAt, Expr::current_timestamp())
            .filter(Column::Id.eq(id))
            .filter(Column::DeletedAt.is_null())
            .exec_with_returning(txn)
            .await?
            .into_iter()
            .next()
            .ok_or(ModelError::EntityNotFound)?;
        record_save(
            txn,
            actor,
            &item,
            Reason::of_edit(revert_of),
            revert_of,
            request_id,
        )
        .await?;
        Ok(item)
    }

    /// Moves this live menu item as `actor` to `index` among the live items
    /// of `parent_id` (ADR 0018 §3.3, parity MENU-03): takes it out of its
    /// list, inserts it at `index`, clamped, gives each list that the move
    /// touches the positions `0..n-1` in its new order in two steps, writes
    /// the `reorder` entry, labelled with the item's name, in `txn`, and
    /// returns the stored item. The items under it go with it.
    ///
    /// - `self`: an active model with the item's `id`, the only column that is
    ///   read: the move reads the item itself, under its lock.
    /// - `txn`: the move's transaction from [`begin_move`]; the caller
    ///   commits it, or rolls it back on any error.
    /// - `actor`: who moves it.
    /// - `parent_id`: the parent that the request named, `None` for the top
    ///   level: the item's own, which reorders it among its siblings, or
    ///   another one.
    /// - `index`: where the item goes among its new siblings, from 0, as the
    ///   request named it; any integer, clamped to the list
    ///   (`crate::domain::tree::insertion_index`).
    /// - `request_id`: Loco's request id, written on the entry; `None`
    ///   outside a request.
    ///
    /// It reads the item first without a lock, then locks the live siblings
    /// when the parent stays, or the table when it changes (the module
    /// documentation says how and why), and plans with what it read under
    /// that lock. It writes no revision and leaves the audit columns alone;
    /// a move that changes no place writes nothing at all.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditMenuItemError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live item has the id;
    /// - [`ModelError::Any`] with a [`MenuMoveError`] ([`refused_move`]) when
    ///   the new parent is missing or in the trash, is the item or one of the
    ///   items under it, or would take them deeper than [`MENU_MAX_DEPTH`]
    ///   levels;
    /// - [`ModelError::Message`] when the stored rows cannot take the move
    ///   (`crate::domain::tree::TreeMoveError`, a defect in the stored data
    ///   that the sibling index and the moves' checks keep out);
    /// - every error of [`activity_log::record`], among them a refused
    ///   entry;
    /// - [`ModelError::DbErr`] when another statement fails.
    pub async fn move_to(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        parent_id: Option<i64>,
        index: i64,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = match self.id {
            ActiveValue::Set(id) | ActiveValue::Unchanged(id) => id,
            ActiveValue::NotSet => return Err(ModelError::wrap(EditMenuItemError::NoId)),
        };
        // Which way: the parent as read now. The rows read under the way's
        // lock are the ones that count.
        let current = Model::find_live_by_id(txn, id).await?;
        if current.parent_id == parent_id {
            let savepoint = txn.begin().await?;
            let siblings = lock_live_children(&savepoint, parent_id).await?;
            if let Some(item) = siblings.iter().find(|sibling| sibling.id == id).cloned() {
                // The list's locks stay with the move's transaction.
                savepoint.commit().await?;
                let plan = plan_menu_move(&siblings, id, parent_id, index)?;
                return write_move(txn, actor, item, &plan, request_id).await;
            }
            // It left the list between the two reads: a move to another
            // parent took it, or it went to the trash. The list's locks go
            // back, and the way of a move to another parent reads it again.
            savepoint.rollback().await?;
        }
        let menu = lock_live_menu(txn).await?;
        let item = menu
            .iter()
            .find(|row| row.id == id)
            .cloned()
            .ok_or(ModelError::EntityNotFound)?;
        let plan = plan_menu_move(&menu, id, parent_id, index)?;
        write_move(txn, actor, item, &plan, request_id).await
    }

    /// Moves this live menu item to the trash as `actor`, with a `delete`
    /// entry ([`trash::move_to_trash`]), closes its gap in its list, and
    /// returns the stored row (ADR 0011 §3, ADR 0018 §3.3).
    ///
    /// - `self`: an active model with the item's `id`, the only column that
    ///   is read.
    /// - `txn`: the delete's transaction from [`begin_write`]; the caller
    ///   commits it, or rolls it back on any error.
    /// - `actor`: who deletes it; its user id becomes `deleted_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// It takes [`PARENT_CHANGE_LOCK`] first and reads the menu under it
    /// (the module documentation says why). The live items after it in its
    /// list move up by one, with no entry and no revision of their own, and
    /// keep their audit columns (ADR 0099 §5); the item keeps its
    /// stored position.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditMenuItemError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no live item has the id;
    /// - [`ModelError::Any`] with [`ChildrenInTheWay`] while live items are
    ///   under it; nothing was written then;
    /// - [`ModelError::Message`] when the stored positions of its list cannot
    ///   be renumbered, a defect;
    /// - every other error of [`trash::move_to_trash`].
    pub async fn move_to_trash(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = stored_id(&self)?;
        let menu = lock_live_menu(txn).await?;
        let item = menu
            .iter()
            .find(|row| row.id == id)
            .cloned()
            .ok_or(ModelError::EntityNotFound)?;
        // Under the lock, no save can add an item under it until the commit.
        let children = named(txn, Model::find_live().filter(Column::ParentId.eq(id))).await?;
        if children.total > 0 {
            return Err(ModelError::wrap(ChildrenInTheWay { items: children }));
        }
        let deleted = trash::move_to_trash::<Entity>(txn, actor, self, request_id).await?;
        close_gap(txn, &menu, &item).await?;
        Ok(deleted)
    }

    /// Brings this menu item back from the trash as `actor`, under the
    /// parent that it kept and last among the live items there, with a
    /// `restore` entry ([`trash::restore_with`]), and returns the stored row
    /// (ADR 0011 §3, ADR 0018 §3.3).
    ///
    /// - `self`: an active model with the item's `id`, the only column that
    ///   is read.
    /// - `txn`: the restore's transaction from [`begin_write`]; the caller
    ///   commits it, or rolls it back on any error.
    /// - `actor`: who restores it; its user id becomes `updated_by`.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// It takes [`PARENT_CHANGE_LOCK`] first, reads the menu and the item
    /// under it, and locks the page that the item links `FOR SHARE` (the
    /// module documentation says why), then checks the place with
    /// [`menu::check_restore`]. Its new position is one more than the largest
    /// of its new siblings', 0 for the first, set in the step's own
    /// statement.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditMenuItemError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no item in the trash has the id;
    /// - [`ModelError::Any`] with [`RestoreRefused`] while its parent is in
    ///   the trash, while its parent is too deep for it, or while its page is
    ///   in the trash; nothing was written then;
    /// - [`ModelError::Message`] when the stored menu is no tree, a defect,
    ///   and the errors of [`next_position`];
    /// - every other error of [`trash::restore_with`].
    pub async fn restore(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = stored_id(&self)?;
        let menu = lock_live_menu(txn).await?;
        // Read again under the lock: a step of the same item that held it
        // has committed, so a restore after a restore or a purge finds no
        // item in the trash.
        let item = Model::find_trashed_by_id(txn, id).await?;
        let page = lock_linked_page(txn, item.page_id).await?;
        let nodes: Vec<Node<i64>> = menu.iter().map(node).collect();
        let checked =
            menu::check_restore(&nodes, node(&item), page.as_ref().map(|(page, _)| *page));
        if let Err(reason) = checked {
            let name = match (reason, item.parent_id, page) {
                (MenuRestoreError::Defect(defect), _, _) => {
                    return Err(ModelError::Message(format!(
                        "the menu cannot take item {id} back: {defect}"
                    )));
                }
                (MenuRestoreError::PageTrashed, _, Some((_, title))) => title,
                (_, Some(parent), _) => name_of(txn, parent).await?,
                (_, None, _) => {
                    return Err(ModelError::Message(format!(
                        "the restore of menu item {id} was refused for a parent or a page \
                         that it does not have: {reason}"
                    )));
                }
            };
            return Err(ModelError::wrap(RestoreRefused { reason, name }));
        }
        let position = next_position(txn, item.parent_id).await?;
        trash::restore_with::<Entity>(
            txn,
            actor,
            self,
            vec![(Column::Position, Expr::value(position))],
            request_id,
        )
        .await
    }

    /// Deletes this menu item in the trash for good as `actor`, with its
    /// revisions and a `purge` entry that keeps its name ([`trash::purge`]),
    /// and returns the row as it was (ADR 0011 §6). A menu item owns no file.
    ///
    /// - `self`: an active model with the item's `id`, the only column that
    ///   is read.
    /// - `txn`: the **outermost** transaction of the purge, from
    ///   [`begin_write`], which becomes a permanent-delete transaction; the
    ///   caller commits it, or rolls it back on any error.
    /// - `actor`: who purges it.
    /// - `request_id`: Loco's request id, for the entry; `None` outside a
    ///   request.
    ///
    /// It takes [`PARENT_CHANGE_LOCK`] first, as the other steps do, so that
    /// a restore of the item or of an item under it waits for it or it for
    /// them, and then reads the item and the items under it.
    ///
    /// # Errors
    ///
    /// - [`ModelError::Any`] with [`EditMenuItemError::NoId`] when `self`
    ///   has no `id`, before any query;
    /// - [`ModelError::EntityNotFound`] when no item in the trash has the id;
    /// - [`ModelError::Any`] with [`ChildrenInTheWay`] while any item, live
    ///   or in the trash, is under it; nothing was written then;
    /// - every other error of [`trash::purge`].
    pub async fn purge(
        self,
        txn: &DatabaseTransaction,
        actor: Actor,
        request_id: Option<String>,
    ) -> ModelResult<Model> {
        let id = stored_id(&self)?;
        lock_menu(txn).await?;
        Model::find_trashed_by_id(txn, id).await?;
        let children = named(txn, Entity::find().filter(Column::ParentId.eq(id))).await?;
        if children.total > 0 {
            return Err(ModelError::wrap(ChildrenInTheWay { items: children }));
        }
        trash::purge::<Entity>(txn, actor, self, request_id).await
    }
}
