//! The pure part of the menu step (docs/design/data-migration.md §6.11): from
//! the rows of the legacy `menu_items` to the rows of `menu_items`, the
//! Információk menü of the public site.
//!
//! `id`, `name`, `type` (as `kind`), `link` and `parent_id` are copied
//! verbatim (§5.3). The rest:
//!
//! - **`page_id`** is the page of a `page_link`, and NULL on every other kind.
//!   The old edit form left the id of a page on some of those, which means
//!   nothing there; the report lists the items that lose one
//!   ([`MenuPart::cleared_page_ids`]).
//! - **`created_at` and `updated_at`** are the legacy `TIMESTAMP`s, UTC
//!   instants (§5.2). A NULL becomes the run's `snapshot_at` and is counted in
//!   the report ([`MenuPart::null_instants`]).
//! - **`position`** is the place that the live site gives the item, below.
//!
//! **The served order** (§6.11; ADR 0018 §3.6). Both public APIs of today
//! order the items of one parent by `lft`. MySQL sorts NULL first, and leaves
//! the rows of equal keys in the order in which it reads them, so the items
//! that were created after the last reorder, whose `lft` is NULL, stand first,
//! in the physical order of the table. [`Menu`] therefore keeps its items in
//! the order in which the source answered them, and [`Menu::new`] takes them
//! as a list: no map, no index and no sort may stand between the source's
//! answer and [`Menu::levels`]. Within each level the items without `lft`
//! come first, in that order, then the numbered ones by `lft`, and the
//! positions of the items that are written are 0 to n-1 ([`Menu::placed`]).
//!
//! **D9** (§8.1, [`Unpositioned`]): physical order is an accident of storage,
//! so every level that holds an item without `lft` needs a signed
//! `[[menu_unpositioned]]` entry with the order that the live public API
//! serves. The entry's order is the precondition ([`Value::ServedOrder`]):
//! it holds only while the source has exactly these items without `lft`, in
//! exactly this order.
//!
//! **The checks of the whole menu** ([`Menu::new`], [`MenuRule`]) come before
//! the first row of any table is written, as the pages' assertions do (§4.2),
//! and name every row that breaks one. Two groups:
//!
//! - **The shape of the tree, and a value that the import would lose.** A row
//!   that breaks one of these stops both modes: a value in the dropped
//!   `deleted_at` (§6.11), a third level (ADR 0018 §3.6), a cycle, whose items
//!   are on no level at all, and two items of one parent with one `lft`. MySQL
//!   shows such a pair in an order that no document pins, so the import refuses
//!   to choose, in a dry run too: the maintainer's answer to D403 ("Yes, stop
//!   and name them, as built", research: DECISIONS R89 (D403)).
//! - **An item that points at nothing**: a parent that no item is, a
//!   `page_link` without its page, and a `page_link` that has a `link` too.
//!   ADR 0018 §3.6 has these among the pre-checks that stop the import, and
//!   they still stop `apply`. In a dry run each refuses its row alone, by the
//!   name of the target's own constraint ([`PARENT_KEY`], [`PAGE_KEY`],
//!   [`PAGE_CHECK`], [`LINK_CHECK`]): the maintainer had it list them and go on
//!   (D402, ADR 0139).
//!
//! **The rules of a single row** ([`MenuItem::import`]) refuse it alone, so a
//! dry run lists it, goes on without it and fails at its end, while `apply`
//! stops there (§4.2, ADR 0047 §2): in a dry run the second group above, and in
//! both modes the rules of the kind and of a menu item save, with the
//! differences that §4.3 makes for an imported row: a NULL or an unknown kind, a
//! name that is empty or only white space, and an `internal_link` or
//! `external_link` without a link or with one that a save would refuse
//! ([`crate::domain::menu`]). A name or a link over its length limit is
//! imported and reported ([`Exemption::LengthLimit`]). Nothing is trimmed, so a
//! link with white space around it breaks the link's rule.
//!
//! **What a refused row takes with it** ([`Menu::left_out`]). An item under a
//! refused one has no parent in the target, and a `page_link` whose page a dry
//! run left out has no page, so each is refused in its turn and listed, by the
//! foreign key that the database would name. The menu works them all out before
//! a row is written, because the items that are left stand at 0 to n-1 without a
//! gap, as they do once the editors have deleted a refused item. D9 still
//! compares an entry with the whole list of the source, so that an entry that
//! was signed stays valid while an item of its level is broken; but nothing asks
//! the editors to order an item that is left out ([`Unpositioned`]).
//!
//! **V9** (§10, [`verify_order`]): the stored menu, read back in the order of
//! its positions, is the signed order of each level followed by its other
//! items with `lft` ascending. It reads the entries and the legacy rows, not
//! the positions that this module computed, so a mistake there fails it. It
//! names no id of production: the pinned order of §6.11 is the resolution
//! file's, as the maintainer confirmed (research: DECISIONS R89 (D404)), and
//! `tests/domain/import_menu_order.rs` holds the table of §6.11 against the
//! rules here.
//!
//! No message shows a stored value: a refusal names the rule and the ids.
//!
//! [`Exemption::LengthLimit`]: super::tables::Exemption::LengthLimit

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    num::NonZeroU32,
};

use chrono::{DateTime, Utc};

use super::{
    defects::{Decisions, DefectId, DefectRule, Instance, Proposal, PublicPath, Subject, Value},
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail},
    options::Mode,
    resolutions::MenuUnpositioned,
    tables::{CheckOutcome, ExemptedRow, ResolvedIds, RowRefusal, TargetRule, first_ids},
    times::SourceTime,
    values::RowKey,
};
use crate::domain::{
    input,
    menu::{
        KIND_FIELD, LINK_FIELD, LINK_MAX_CHARS, MENU_MAX_DEPTH, MenuItemKind, MenuItemRevision,
        MenuTarget, NAME_FIELD, NAME_MAX_CHARS, PAGE_ID_FIELD, PARENT_ID_FIELD, is_external_link,
        is_internal_link,
    },
    tree::{self, Node},
};

/// The legacy table of the menu items.
pub const LEGACY_TABLE: &str = "menu_items";

/// The columns of `menu_items` that V11 compares with the source (§10), in
/// the order of [`MenuItem::expected_times`].
pub const TIME_COLUMNS: [&str; 2] = ["created_at", "updated_at"];

/// The name of the `menu_items` table's CHECK that keeps the kind to the three
/// known ones (migration `m20261210_200000_menu_items`), which a refusal of an
/// unknown kind names. `tests/tasks/import_menu_items.rs` checks that the
/// database names the same.
pub const KIND_CHECK: &str = "menu_items_kind_known";

/// The foreign key of the table that refuses an item whose parent is not
/// there. This one and the next three are the database's names too, as
/// [`KIND_CHECK`] is, and the same test checks them.
pub const PARENT_KEY: &str = "menu_items_parent_id_fkey";

/// The foreign key of the table that refuses a `page_link` whose page is not
/// there.
pub const PAGE_KEY: &str = "menu_items_page_id_fkey";

/// The CHECK of the table that a `page_link`, and no other kind, has a page.
pub const PAGE_CHECK: &str = "menu_items_page_link_has_page";

/// The CHECK of the table that every kind but `page_link` has a link, and that
/// one none.
pub const LINK_CHECK: &str = "menu_items_other_kinds_have_link";

/// The form of the link of an `internal_link` ([`is_internal_link`]), as
/// [`TargetRule::LegacyForm`] names it. A save's own message covers both kinds
/// of links in one, so it would not say which one the item needs.
pub const INTERNAL_LINK_FORM: &str =
    "a path of the site that starts with a single / and holds no white space or control character";

/// The form of the link of an `external_link` ([`is_external_link`]), as
/// [`TargetRule::LegacyForm`] names it.
pub const EXTERNAL_LINK_FORM: &str =
    "an absolute http or https address with a host and without white space";

/// How V4 compares `menu_items` ([`MenuItem::expected_cells`]). The rows are
/// listed in the report: the live site shows every one.
pub const DIGESTS: DigestedTable = DigestedTable {
    table: "menu_items",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(NAME_FIELD),
        DigestColumn::source(KIND_FIELD),
        // NULL on every kind but `page_link` (§6.11).
        DigestColumn::transform(PAGE_ID_FIELD),
        DigestColumn::source(LINK_FIELD),
        DigestColumn::source(PARENT_ID_FIELD),
        DigestColumn::transform("position"),
        // A NULL becomes `snapshot_at` (§5.2).
        DigestColumn::transform("created_at"),
        DigestColumn::transform("updated_at"),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `menu_items`, but for `rgt` and `depth`, which the
/// import drops without reading them (§9.2): they say nothing that
/// `parent_id` and `lft` do not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyMenuItem {
    /// The item's id, which it keeps.
    pub id: NonZeroU32,
    /// The name, as stored.
    pub name: String,
    /// The kind, from the column `type`, which admits NULL.
    pub kind: Option<String>,
    /// The path of an `internal_link` or the address of an `external_link`.
    pub link: Option<String>,
    /// The page of a `page_link`; meaningless on another kind.
    pub page_id: Option<i64>,
    /// The item that this one stands under, `None` on the top level.
    pub parent_id: Option<i64>,
    /// The left edge in the nested set, which orders the items of one parent;
    /// `None` for an item that was created after the last reorder.
    pub lft: Option<u32>,
    /// When the item was created, a UTC instant.
    pub created_at: Option<DateTime<Utc>>,
    /// When the item was last changed, a UTC instant.
    pub updated_at: Option<DateTime<Utc>>,
    /// When the item was deleted, dropped after the assertion that it is
    /// NULL.
    pub deleted_at: Option<DateTime<Utc>>,
}

impl LegacyMenuItem {
    /// The kind of the item.
    ///
    /// # Errors
    ///
    /// The rule of the target's `kind` that refuses the row:
    /// [`TargetRule::NotNull`] for NULL, and [`TargetRule::Check`] with
    /// [`KIND_CHECK`] for a text that is none of the three kinds.
    fn known_kind(&self) -> Result<MenuItemKind, TargetRule> {
        let kind = TargetRule::not_null(KIND_FIELD, self.kind.as_deref())?;
        MenuItemKind::from_stored(kind).ok_or_else(|| check(KIND_CHECK))
    }

    /// The link of an item that links no page, as stored.
    ///
    /// - `is_link`: whether a text is a link of the item's kind.
    /// - `form`: the form that `is_link` asks for, for the refusal.
    ///
    /// # Errors
    ///
    /// The rule that refuses the row, a save's without its trimming and its
    /// length limit: a [`TargetRule::Field`] for a link that is missing, empty
    /// or only white space, and a [`TargetRule::LegacyForm`] for another text
    /// that is no such link.
    fn own_link(
        &self,
        is_link: fn(&str) -> bool,
        form: &'static str,
    ) -> Result<String, TargetRule> {
        let link = self.link.as_deref().unwrap_or_default();
        input::required_text(LINK_FIELD, link, usize::MAX).map_err(TargetRule::Field)?;
        if is_link(link) {
            Ok(link.to_owned())
        } else {
            Err(TargetRule::LegacyForm {
                column: LINK_FIELD,
                form,
            })
        }
    }

    /// What the item links.
    ///
    /// - `pages`: the ids of the legacy pages.
    ///
    /// # Errors
    ///
    /// The rule of the target that refuses the row: that of [`Self::known_kind`]
    /// or [`Self::own_link`], and for a `page_link` [`LINK_CHECK`] when it has a
    /// link, also an empty one, which the import would lose, [`PAGE_CHECK`]
    /// when it names no page, and [`PAGE_KEY`] when the source has no page of
    /// that id.
    fn target(&self, pages: &BTreeSet<i64>) -> Result<MenuTarget, TargetRule> {
        match self.known_kind()? {
            MenuItemKind::PageLink if self.link.is_some() => Err(check(LINK_CHECK)),
            MenuItemKind::PageLink => {
                let page = self.page_id.ok_or_else(|| check(PAGE_CHECK))?;
                if pages.contains(&page) {
                    Ok(MenuTarget::Page(page))
                } else {
                    Err(foreign_key(PAGE_KEY))
                }
            }
            MenuItemKind::InternalLink => self
                .own_link(is_internal_link, INTERNAL_LINK_FORM)
                .map(MenuTarget::Internal),
            MenuItemKind::ExternalLink => self
                .own_link(is_external_link, EXTERNAL_LINK_FORM)
                .map(MenuTarget::External),
        }
    }
}

/// The CHECK `constraint` as the rule that refuses a row.
fn check(constraint: &str) -> TargetRule {
    TargetRule::Check {
        constraint: constraint.to_owned(),
    }
}

/// The foreign key `constraint` as the rule that refuses a row.
fn foreign_key(constraint: &str) -> TargetRule {
    TargetRule::ForeignKey {
        constraint: constraint.to_owned(),
    }
}

/// A rule that every row of the legacy menu has to meet, or the run stops
/// before its first table: the first four in both modes, and the others, those
/// with a [`Self::constraint`], in `apply` alone (the module documentation says
/// why).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MenuRule {
    /// `deleted_at` is NULL: the import drops the column.
    DeletedAt,
    /// No item is its own parent or stands under itself.
    Cycle,
    /// No item is on a level below [`MENU_MAX_DEPTH`].
    Depth,
    /// No two items of one parent have the same `lft`.
    SharedLft,
    /// `parent_id` is NULL or the id of an item.
    Parent,
    /// The page that a `page_link` names is one that the source has.
    Page,
    /// A `page_link` names a page.
    NoPage,
    /// A `page_link` has no `link`, not even an empty one.
    LinkOfPageLink,
}

impl MenuRule {
    /// The rules that only `apply` stops at.
    const OF_APPLY: [Self; 4] = [Self::Parent, Self::Page, Self::NoPage, Self::LinkOfPageLink];

    /// The constraint of the target that refuses a row which breaks the rule,
    /// and by which a dry run lists that row and goes on (ADR 0139); `None` for
    /// a rule that stops a dry run too.
    #[must_use]
    pub fn constraint(self) -> Option<TargetRule> {
        match self {
            Self::DeletedAt | Self::Cycle | Self::Depth | Self::SharedLft => None,
            Self::Parent => Some(foreign_key(PARENT_KEY)),
            Self::Page => Some(foreign_key(PAGE_KEY)),
            Self::NoPage => Some(check(PAGE_CHECK)),
            Self::LinkOfPageLink => Some(check(LINK_CHECK)),
        }
    }

    /// The rule that stops `apply` before the first table at a row that
    /// `refused` refuses, or `None` for a rule of the kind or of a save, which
    /// stops `apply` only when it comes to the row.
    fn of_apply(refused: &TargetRule) -> Option<Self> {
        Self::OF_APPLY
            .into_iter()
            .find(|rule| rule.constraint().as_ref() == Some(refused))
    }
}

impl fmt::Display for MenuRule {
    /// How the rows break the rule, such as `` `deleted_at` is not NULL ``, and
    /// the [`Self::constraint`] behind it, if any, by which a dry run lists the
    /// same row.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeletedAt => f.write_str("`deleted_at` is not NULL"),
            Self::Cycle => f.write_str("the item is its own parent or stands under itself"),
            Self::Depth => write!(
                f,
                "the item is on a level below the {MENU_MAX_DEPTH} that the menu has"
            ),
            Self::SharedLft => f.write_str(
                "`lft` is also the `lft` of another item under the same parent, so the order of \
                 the two is not known",
            ),
            Self::Parent => f.write_str("`parent_id` names no menu item"),
            Self::Page => f.write_str("a `page_link` whose `page_id` names no page"),
            Self::NoPage => f.write_str("a `page_link` without a `page_id`"),
            Self::LinkOfPageLink => f.write_str("a `page_link` with a `link`"),
        }?;
        self.constraint()
            .map_or(Ok(()), |constraint| write!(f, " ({constraint})"))
    }
}

/// The rows of the legacy menu that break a [`MenuRule`], by rule: every row
/// under each rule that it breaks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuRefusal(BTreeMap<MenuRule, Vec<NonZeroU32>>);

impl MenuRefusal {
    /// Records that row `id` breaks `rule`.
    fn add(&mut self, rule: MenuRule, id: NonZeroU32) {
        self.0.entry(rule).or_default().push(id);
    }

    /// The broken rules, each with the rows that break it.
    pub fn iter(&self) -> impl Iterator<Item = (MenuRule, &[NonZeroU32])> {
        self.0.iter().map(|(rule, ids)| (*rule, ids.as_slice()))
    }
}

impl fmt::Display for MenuRefusal {
    /// What to do, then one line per broken rule with the first ids and a
    /// count of the rest, and never a value of a row.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "refusing to import: `{LEGACY_TABLE}` holds rows that the menu cannot take \
             (data-migration.md §6.11, §4.2). The editors fix the items in the current admin \
             before the final dump, or the importer gets a rule for them. Never edit the legacy \
             database (ADR 0017 §4):"
        )?;
        for (rule, ids) in self.iter() {
            write!(f, "\n- {rule}: `{LEGACY_TABLE}` id {}", first_ids(ids))?;
        }
        Ok(())
    }
}

impl std::error::Error for MenuRefusal {}

/// A legacy menu item that meets every [`MenuRule`] of the run's mode. A rule of
/// the target may still refuse its row ([`Self::import`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    /// The item's id, which it keeps.
    pub id: NonZeroU32,
    /// The name, as stored.
    pub name: String,
    /// The page, path or address that the item links, or the rule about the
    /// kind, the page or the link that refuses the row.
    pub target: Result<MenuTarget, TargetRule>,
    /// The item that this one stands under, `None` on the top level, or
    /// [`PARENT_KEY`], which refuses the row, when no item is the parent that
    /// it names. Such an item is on no level.
    pub parent: Result<Option<NonZeroU32>, TargetRule>,
    /// The legacy place among the items of its parent, `None` for an item
    /// without one.
    pub lft: Option<u32>,
    /// Whether the legacy row has a `page_id` that the import does not keep,
    /// because the item is no `page_link`.
    pub drops_page_id: bool,
    /// Whether that `page_id` names no legacy page: a shape that the report
    /// counts ([`super::shapes`]).
    pub drops_missing_page: bool,
    /// When the item was created, `None` where the legacy row does not say.
    pub created_at: Option<DateTime<Utc>>,
    /// When the item was last changed, `None` where the legacy row does not
    /// say.
    pub updated_at: Option<DateTime<Utc>>,
}

impl MenuItem {
    /// Checks the item against the rules of a single row, as the module
    /// documentation says, and returns the state that the row and its `import`
    /// revision hold (§5.4), with the rules that the row is exempted from.
    ///
    /// # Errors
    ///
    /// The [`TargetRule`] of the first field that breaks a rule the import
    /// keeps, in the order of a save
    /// ([`MenuItemInput::check`](crate::domain::menu::MenuItemInput::check)): a
    /// [`TargetRule::Field`] for a name that is empty or only white space, then
    /// [`TargetRule::NotNull`] for a NULL kind, the [`TargetRule::Check`]
    /// [`KIND_CHECK`] for an unknown one, then, for a `page_link`,
    /// [`LINK_CHECK`], [`PAGE_CHECK`] or [`PAGE_KEY`], and for the other kinds a
    /// [`TargetRule::Field`] for a missing link and a
    /// [`TargetRule::LegacyForm`] for one that is no link of its kind, and last
    /// the [`TargetRule::ForeignKey`] [`PARENT_KEY`] for a missing parent.
    pub fn import(&self) -> Result<(MenuItemRevision, Vec<ExemptedRow>), TargetRule> {
        // No upper limits here: the lengths are only reported.
        input::required_text(NAME_FIELD, &self.name, usize::MAX).map_err(TargetRule::Field)?;
        let target = self.target.as_ref().map_err(Clone::clone)?;
        self.parent.as_ref().map_err(Clone::clone)?;
        let link = target.link();
        let name_over = ExemptedRow::over_length(self.id, NAME_FIELD, &self.name, NAME_MAX_CHARS);
        let link_over = link
            .and_then(|link| ExemptedRow::over_length(self.id, LINK_FIELD, link, LINK_MAX_CHARS));
        let imported = MenuItemRevision {
            name: self.name.clone(),
            kind: target.kind().as_str().to_owned(),
            page_id: target.page_id(),
            link: link.map(ToOwned::to_owned),
        };
        Ok((imported, name_over.into_iter().chain(link_over).collect()))
    }

    /// What V4 expects the item's row to hold, in the order of [`DIGESTS`].
    /// A `snapshot_at` in the place of a NULL time is a value of the run
    /// (§11.2).
    ///
    /// - `imported`: what [`Self::import`] made of the row.
    /// - `place`: the item's parent and its place among its siblings
    ///   ([`Menu::placed`]).
    /// - `snapshot_at`: the run's argument.
    #[must_use]
    pub fn expected_cells(
        &self,
        imported: &MenuItemRevision,
        place: PlacedItem,
        snapshot_at: DateTime<Utc>,
    ) -> Vec<ExpectedCell> {
        let instant = |stored: Option<DateTime<Utc>>| {
            stored.map_or(ExpectedCell::snapshot_at(snapshot_at), |instant| {
                DigestValue::Instant(instant).into()
            })
        };
        let mut cells: Vec<ExpectedCell> = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::text(&self.name).into(),
            DigestValue::text(&imported.kind).into(),
            DigestValue::optional_integer(imported.page_id).into(),
            DigestValue::optional_text(imported.link.as_deref()).into(),
            DigestValue::optional_integer(place.parent.map(|id| id.get().into())).into(),
            DigestValue::Integer(place.position.into()).into(),
            instant(self.created_at),
            instant(self.updated_at),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }

    /// The source's side of V11 for this item, in the order of
    /// [`TIME_COLUMNS`]: the two legacy instants, each the run's `snapshot_at`
    /// where the legacy row has none (§5.2).
    ///
    /// - `snapshot_at`: the run's argument.
    #[must_use]
    pub fn expected_times(&self, snapshot_at: DateTime<Utc>) -> [SourceTime; TIME_COLUMNS.len()] {
        [self.created_at, self.updated_at]
            .map(|stored| SourceTime::Instant(stored.unwrap_or(snapshot_at)))
    }
}

/// The items of one parent, or of the top level, in the two groups that the
/// live site shows one after the other, those that the target does not take
/// included ([`Menu::left_out`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Level {
    /// The parent, `None` for the top level.
    pub parent: Option<NonZeroU32>,
    /// The items without `lft`, in the order in which the source stores them,
    /// which is what a D9 entry signs.
    pub unpositioned: Vec<NonZeroU32>,
    /// The other items, by `lft`.
    pub numbered: Vec<NonZeroU32>,
    /// Where the live site shows the pages that the items without `lft`
    /// link, in the order of these items. An item with a link of its own has
    /// none, and neither has one that is left out.
    pub paths: Vec<PublicPath>,
}

impl Level {
    /// The level's items in the order in which the live site serves them.
    fn served(&self) -> impl Iterator<Item = NonZeroU32> {
        self.unpositioned.iter().chain(&self.numbered).copied()
    }
}

/// The legacy menu, whose rows meet every [`MenuRule`] of the run's mode
/// ([`Menu::new`]), in the order in which the source stores them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    items: Vec<MenuItem>,
}

impl Menu {
    /// Checks every row of the legacy menu against every [`MenuRule`] of
    /// `mode`.
    ///
    /// - `rows`: every row of the table, **in the order in which the source
    ///   answered a `SELECT` without an `ORDER BY`** (§6.11, step 1). The
    ///   menu keeps this order.
    /// - `pages`: the ids of every row of the legacy `pages`.
    /// - `mode`: what the run does with an item that points at nothing (ADR
    ///   0139). `apply` refuses the menu, so it writes no table before it stops
    ///   and names all of them at once. A dry run takes the menu, and
    ///   [`MenuItem::import`] refuses the row.
    ///
    /// # Errors
    ///
    /// [`MenuRefusal`], with every row that breaks a rule, under each rule
    /// that it breaks. An item that stands under a missing parent or a cycle is
    /// not listed for its depth, which nobody can tell, and an item under a
    /// refused one only for a rule that it breaks itself. A kind, a name or a
    /// link that no save would take is no error here in either mode:
    /// [`MenuItem::import`] refuses its row.
    pub fn new(
        rows: &[LegacyMenuItem],
        pages: &BTreeSet<i64>,
        mode: Mode,
    ) -> Result<Self, MenuRefusal> {
        let ids: BTreeMap<i64, NonZeroU32> = rows
            .iter()
            .map(|row| (row.id.get().into(), row.id))
            .collect();
        let nodes: Vec<Node<i64>> = rows
            .iter()
            .map(|row| Node {
                id: row.id.get().into(),
                parent: row.parent_id,
                // The depth does not depend on it.
                position: 0,
            })
            .collect();
        let shared = shared_lfts(rows);

        let mut refusal = MenuRefusal::default();
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let id = i64::from(row.id.get());
            if row.deleted_at.is_some() {
                refusal.add(MenuRule::DeletedAt, row.id);
            }
            match tree::depth(&nodes, id) {
                Some(depth) if depth > usize::from(MENU_MAX_DEPTH) => {
                    refusal.add(MenuRule::Depth, row.id);
                }
                // An item on a cycle is a descendant of itself; one that only
                // hangs below a cycle is not.
                None if is_below_itself(&nodes, id) => refusal.add(MenuRule::Cycle, row.id),
                _ => {}
            }
            if shared.contains(&row.id) {
                refusal.add(MenuRule::SharedLft, row.id);
            }
            let target = row.target(pages);
            let parent = row.parent_id.map_or(Ok(None), |parent| {
                ids.get(&parent)
                    .copied()
                    .map(Some)
                    .ok_or_else(|| foreign_key(PARENT_KEY))
            });
            if mode == Mode::Apply {
                // Read from the parent and the target and not from `import`,
                // which stops at the first rule: a row with a blank name and a
                // missing parent is named here too.
                let refused = [parent.as_ref().err(), target.as_ref().err()];
                for rule in refused.into_iter().flatten().filter_map(MenuRule::of_apply) {
                    refusal.add(rule, row.id);
                }
            }
            // Of an unknown kind, nobody can tell; its row is refused.
            let dropped_page = row
                .page_id
                .filter(|_| row.known_kind().is_ok_and(|kind| !kind.links_a_page()));
            items.push(MenuItem {
                id: row.id,
                name: row.name.clone(),
                target,
                parent,
                lft: row.lft,
                drops_page_id: dropped_page.is_some(),
                drops_missing_page: dropped_page.is_some_and(|page| !pages.contains(&page)),
                created_at: row.created_at,
                updated_at: row.updated_at,
            });
        }
        if refusal == MenuRefusal::default() {
            Ok(Self { items })
        } else {
            Err(refusal)
        }
    }

    /// The items, in the order in which the source stores them.
    #[must_use]
    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    /// The top level and the level under every item, in id order after the
    /// top level. A level without an item is there too, empty: the top level
    /// and every item are levels that a D9 entry can name.
    ///
    /// - `paths`: where the live site shows each legacy page, by its id.
    /// - `left_out`: the items of [`Self::left_out`], whose pages get no path.
    #[must_use]
    pub fn levels(
        &self,
        paths: &BTreeMap<i64, PublicPath>,
        left_out: &BTreeSet<NonZeroU32>,
    ) -> Vec<Level> {
        let mut parents: Vec<Option<NonZeroU32>> =
            self.items.iter().map(|item| Some(item.id)).collect();
        parents.push(None);
        parents.sort_unstable();
        parents
            .into_iter()
            .map(|parent| {
                let children = || {
                    self.items
                        .iter()
                        .filter(move |item| item.parent == Ok(parent))
                };
                // In the order of `items`, which nothing may sort.
                let unpositioned = || children().filter(|item| item.lft.is_none());
                let mut numbered: Vec<(u32, NonZeroU32)> = children()
                    .filter_map(|item| item.lft.map(|lft| (lft, item.id)))
                    .collect();
                // No two of them have one `lft` (`MenuRule::SharedLft`).
                numbered.sort_unstable();
                Level {
                    parent,
                    unpositioned: unpositioned().map(|item| item.id).collect(),
                    numbered: numbered.into_iter().map(|(_, id)| id).collect(),
                    paths: unpositioned()
                        .filter(|item| !left_out.contains(&item.id))
                        .filter_map(|item| {
                            let page = item.target.as_ref().ok()?.page_id()?;
                            paths.get(&page).cloned()
                        })
                        .collect(),
                }
            })
            .collect()
    }

    /// Every item that the target does not take, once, with the rule that
    /// refuses its row: first the items that are refused by themselves, as the
    /// source stores them, then the items under a refused one, each after its
    /// parent. So `apply`, which stops at the first, names a row that the
    /// editors can fix, and a dry run lists every row that it leaves out.
    ///
    /// - `refused_pages`: the rows of `pages` that a dry run left out, because a
    ///   rule of the target refuses them (ADR 0047 §2). A `page_link` to one is
    ///   refused by [`PAGE_KEY`], as one to a page that the source does not
    ///   have.
    #[must_use]
    pub fn left_out(&self, refused_pages: &[RowRefusal]) -> Vec<(NonZeroU32, TargetRule)> {
        let refused_pages: BTreeSet<&RowKey> = refused_pages.iter().map(|page| &page.key).collect();
        let by_itself = |item: &MenuItem| {
            item.import().err().or_else(|| {
                let page = item.target.as_ref().ok()?.page_id()?;
                refused_pages
                    .contains(&RowKey::id(page))
                    .then(|| foreign_key(PAGE_KEY))
            })
        };
        let mut left_out: Vec<(NonZeroU32, TargetRule)> = self
            .items
            .iter()
            .filter_map(|item| Some((item.id, by_itself(item)?)))
            .collect();
        let mut ids: BTreeSet<NonZeroU32> = left_out.iter().map(|(id, _)| *id).collect();
        // The list grows while it is read. An item is added once, so this ends.
        let mut next = 0;
        while let Some((parent, _)) = left_out.get(next) {
            let parent = Ok(Some(*parent));
            for item in self.items.iter().filter(|item| item.parent == parent) {
                if ids.insert(item.id) {
                    left_out.push((item.id, foreign_key(PARENT_KEY)));
                }
            }
            next += 1;
        }
        left_out
    }

    /// Every item that is written, with its place, 0 to n-1 among the written
    /// items of its parent in the served order, and every parent before its
    /// children, so that the writer inserts no item before the one that it
    /// stands under.
    ///
    /// - `left_out`: the items of [`Self::left_out`], which get no place and
    ///   leave no gap.
    #[must_use]
    pub fn placed(&self, left_out: &BTreeSet<NonZeroU32>) -> Vec<(&MenuItem, PlacedItem)> {
        let by_id: BTreeMap<NonZeroU32, &MenuItem> =
            self.items.iter().map(|item| (item.id, item)).collect();
        let levels: BTreeMap<Option<NonZeroU32>, Level> = self
            .levels(&BTreeMap::new(), left_out)
            .into_iter()
            .map(|level| (level.parent, level))
            .collect();
        let mut placed = Vec::with_capacity(self.items.len());
        // Level by level from the top. The menu has no cycle, and an item with a
        // missing parent is left out with everything under it, so this comes to
        // every other item once.
        let mut parents = VecDeque::from([None]);
        while let Some(parent) = parents.pop_front() {
            let Some(level) = levels.get(&parent) else {
                continue;
            };
            let written = level.served().filter(|id| !left_out.contains(id));
            for (position, id) in (0_i32..).zip(written) {
                let place = PlacedItem {
                    id,
                    parent,
                    position,
                };
                placed.extend(by_id.get(&id).map(|item| (*item, place)));
                parents.push_back(Some(id));
            }
        }
        placed
    }
}

/// The rows whose `lft` another row under the same parent has too, over the
/// whole table.
fn shared_lfts(rows: &[LegacyMenuItem]) -> BTreeSet<NonZeroU32> {
    let mut by_place: BTreeMap<(Option<i64>, u32), Vec<NonZeroU32>> = BTreeMap::new();
    for row in rows {
        if let Some(lft) = row.lft {
            by_place
                .entry((row.parent_id, lft))
                .or_default()
                .push(row.id);
        }
    }
    by_place
        .into_values()
        .filter(|ids| ids.len() > 1)
        .flatten()
        .collect()
}

/// Whether the walk up from record `id` comes back to it: the record is on a
/// cycle, not only below one.
fn is_below_itself(nodes: &[Node<i64>], id: i64) -> bool {
    let parents: BTreeMap<i64, Option<i64>> =
        nodes.iter().map(|node| (node.id, node.parent)).collect();
    let mut next = parents.get(&id).copied().flatten();
    // At most one step per record: a longer walk goes round a cycle that the
    // record is not on.
    for _ in nodes {
        match next {
            Some(parent) if parent == id => return true,
            Some(parent) => next = parents.get(&parent).copied().flatten(),
            None => return false,
        }
    }
    false
}

/// D9's rule: a level with an item without `lft`, found as these items in the
/// order in which the source stores them, which is the order that the live
/// site shows and the import keeps. An entry pins it
/// ([`Value::ServedOrder`]); a dry run goes on with it where no entry does.
///
/// An item that a dry run leaves out still counts for the entry: it is in the
/// source, and an entry that was signed with it is no second problem. But it
/// gets no position, so neither the rows of the instance nor the order that the
/// editors are asked to approve name it (ADR 0139).
#[derive(Debug, Clone, Default)]
pub struct Unpositioned {
    /// The items of [`Menu::left_out`].
    pub left_out: BTreeSet<NonZeroU32>,
}

impl Unpositioned {
    /// `order` without the items that are left out.
    fn written(&self, order: &[NonZeroU32]) -> Vec<NonZeroU32> {
        order
            .iter()
            .filter(|id| !self.left_out.contains(id))
            .copied()
            .collect()
    }

    /// `order`, without the items that are left out, as a resolution of D9,
    /// shown as itself.
    fn proposal(&self, order: &[NonZeroU32]) -> Proposal<Vec<NonZeroU32>> {
        let order = self.written(order);
        Proposal {
            resolution: order.clone(),
            shown: Value::ServedOrder(order),
        }
    }
}

impl DefectRule for Unpositioned {
    type Row = Level;
    type Entry = MenuUnpositioned;
    type Resolution = Vec<NonZeroU32>;
    const DEFECT: DefectId = DefectId::D9;

    /// Every level with an item without `lft`, also one whose items without
    /// `lft` are all left out: its entry is judged like any other, and the
    /// sign-off sheet leaves it out, because it has nothing to order.
    fn detect(&self, rows: &[Level]) -> Vec<Instance<Vec<NonZeroU32>>> {
        rows.iter()
            .filter(|level| !level.unpositioned.is_empty())
            .map(|level| {
                Instance::new(
                    Subject::MenuLevel(level.parent),
                    Value::ServedOrder(level.unpositioned.clone()),
                )
                .with_rows(self.written(&level.unpositioned))
                .with_paths(level.paths.clone())
                .with_proposed(self.proposal(&level.unpositioned))
            })
            .collect()
    }

    /// The items without `lft` of the level, an empty list when it has none,
    /// or `None` when no item is the parent that the entry names.
    fn found(&self, rows: &[Level], subject: &Subject) -> Option<Value> {
        rows.iter()
            .find(|level| Subject::MenuLevel(level.parent) == *subject)
            .map(|level| Value::ServedOrder(level.unpositioned.clone()))
    }

    fn resolution(&self, entry: &MenuUnpositioned) -> Proposal<Vec<NonZeroU32>> {
        self.proposal(&entry.served_order)
    }
}

/// The ids that D9 gives a position, for the menu's `import` activity entry
/// (§5.4); empty when every item has one.
///
/// - `unpositioned`: the items without `lft` that are written
///   ([`MenuPart::unpositioned`]).
#[must_use]
pub fn resolved(unpositioned: &[PlacedItem]) -> ResolvedIds {
    let ids: BTreeSet<i64> = unpositioned
        .iter()
        .map(|item| item.id.get().into())
        .collect();
    if ids.is_empty() {
        ResolvedIds::new()
    } else {
        ResolvedIds::from([(DefectId::D9, ids)])
    }
}

/// V9 failed: the levels whose stored order is not the served one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "refusing to import: V9 failed, the stored menu is not in the served order: {} \
     (data-migration.md §10, §6.11)",
    .levels.join("; ")
)]
pub struct MenuOrderFailure {
    /// One sentence part per level, which names the level and the ids.
    pub levels: Vec<String>,
}

/// V9 (data-migration.md §10): each level of the stored menu holds the legacy
/// items of its parent, those without `lft` first, in the order that the
/// signed entry pins, then the others with `lft` ascending.
///
/// - `menu`: the legacy menu.
/// - `decisions`: what the detector decided for [`Unpositioned`]: the signed
///   order of each level with an item without `lft`, or, in a dry run without
///   a valid entry, the source's.
/// - `refused`: the rows of `menu_items` that a dry run left out, because a
///   rule of the target refuses them. They are problems of their own, so V9
///   does not expect them (ADR 0047 §2).
/// - `stored`: the id and the parent of every row of `menu_items`, read back
///   in the order of the positions within each parent.
///
/// # Errors
///
/// [`MenuOrderFailure`], which names every level that differs, with the
/// stored ids and the expected ones.
pub fn verify_order(
    menu: &Menu,
    decisions: &Decisions<Vec<NonZeroU32>>,
    refused: &[RowRefusal],
    stored: &[(i64, Option<i64>)],
) -> Result<(), MenuOrderFailure> {
    let mut found: BTreeMap<Option<i64>, Vec<i64>> = BTreeMap::new();
    for (id, parent) in stored {
        found.entry(*parent).or_default().push(*id);
    }
    // Built from the legacy rows here, not from `Menu::levels`, which the
    // positions come from: V9 is there to find a mistake in them.
    let mut expected: BTreeMap<Option<i64>, Vec<i64>> = BTreeMap::new();
    for (subject, decision) in decisions {
        if let (Subject::MenuLevel(parent), Some(order)) = (subject, decision.resolution()) {
            expected
                .entry(parent.map(|id| id.get().into()))
                .or_default()
                .extend(order.iter().map(|id| i64::from(id.get())));
        }
    }
    let mut numbered: Vec<&MenuItem> = menu
        .items()
        .iter()
        .filter(|item| item.lft.is_some())
        .collect();
    numbered.sort_by_key(|item| item.lft);
    for item in numbered {
        // An item whose parent is missing is on no level.
        if let Ok(parent) = &item.parent {
            expected
                .entry(parent.map(|id| id.get().into()))
                .or_default()
                .push(item.id.get().into());
        }
    }
    let refused: BTreeSet<&RowKey> = refused.iter().map(|refusal| &refusal.key).collect();
    for ids in expected.values_mut() {
        ids.retain(|id| !refused.contains(&RowKey::id(*id)));
    }
    expected.retain(|_, ids| !ids.is_empty());

    let parents: BTreeSet<Option<i64>> = found.keys().chain(expected.keys()).copied().collect();
    let levels: Vec<String> = parents
        .into_iter()
        .filter(|parent| found.get(parent) != expected.get(parent))
        .map(|parent| {
            let level = parent.map_or_else(
                || "the top level".to_owned(),
                |id| format!("the items under {id}"),
            );
            let ids = |by_parent: &BTreeMap<Option<i64>, Vec<i64>>| {
                first_ids(by_parent.get(&parent).into_iter().flatten())
            };
            format!("{level} are {}, expected {}", ids(&found), ids(&expected))
        })
        .collect();
    if levels.is_empty() {
        Ok(())
    } else {
        Err(MenuOrderFailure { levels })
    }
}

/// The place that a menu item gets in the target ([`Menu::placed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedItem {
    /// The item.
    pub id: NonZeroU32,
    /// The item that it stands under, `None` on the top level.
    pub parent: Option<NonZeroU32>,
    /// Its position among the items of its parent, from 0.
    pub position: i32,
}

/// The report's Menu part (data-migration.md §11.3): what the step did with
/// the values that it does not copy. It holds ids, positions and counts, and
/// no value of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuPart {
    /// Every item without `lft` that is written, with the position that it
    /// gets (ADR 0018 §3.6), the top level's first, then by parent, each level
    /// in its order.
    pub unpositioned: Vec<PlacedItem>,
    /// The items whose `page_id` became NULL, because they link no page, by
    /// id.
    pub cleared_page_ids: Vec<NonZeroU32>,
    /// How many NULL `created_at` and `updated_at` values became
    /// `snapshot_at` (§5.2).
    pub null_instants: usize,
    /// How V9 ended.
    pub v9: CheckOutcome,
}

impl MenuPart {
    /// The part of `menu` before V9 has run. Its positions are those of the
    /// items that are written; the rest describes every legacy row, also one
    /// that a dry run leaves out.
    ///
    /// - `menu`: the legacy menu.
    /// - `left_out`: the items of [`Menu::left_out`].
    #[must_use]
    pub fn new(menu: &Menu, left_out: &BTreeSet<NonZeroU32>) -> Self {
        let mut unpositioned: Vec<PlacedItem> = menu
            .placed(left_out)
            .into_iter()
            .filter(|(item, _)| item.lft.is_none())
            .map(|(_, place)| place)
            .collect();
        unpositioned.sort_unstable_by_key(|item| (item.parent, item.position));
        let mut cleared_page_ids: Vec<NonZeroU32> = menu
            .items()
            .iter()
            .filter(|item| item.drops_page_id)
            .map(|item| item.id)
            .collect();
        cleared_page_ids.sort_unstable();
        Self {
            unpositioned,
            cleared_page_ids,
            null_instants: menu
                .items()
                .iter()
                .flat_map(|item| [item.created_at, item.updated_at])
                .filter(Option::is_none)
                .count(),
            v9: CheckOutcome::NotRun,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        import_mysql::{
            defects::{DefectDetector, DefectOutcome, DefectRecord, DefectsPart, PageSlug},
            digests::testing::row_by_column,
            options::Mode,
            resolutions::{ResolutionFile, parse},
            tables::Exemption,
        },
        input::{FieldError, FieldRule},
        menu::{MenuItemInput, MenuItemInputError},
    };

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("a row id")
    }

    fn instant(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("RFC 3339")
            .with_timezone(&Utc)
    }

    /// The run's `snapshot_at` in these tests.
    fn snapshot() -> DateTime<Utc> {
        instant("2026-10-23T17:01:02Z")
    }

    /// The internal link `number` under `parent` at the place `lft`.
    fn item(number: u32, parent: Option<u32>, lft: Option<u32>) -> LegacyMenuItem {
        LegacyMenuItem {
            id: id(number),
            name: format!("Próbapont {number}"),
            kind: Some("internal_link".to_owned()),
            link: Some(format!("/proba/{number}")),
            page_id: None,
            parent_id: parent.map(i64::from),
            lft,
            created_at: Some(instant("2019-03-04T05:06:07Z")),
            updated_at: Some(instant("2020-01-02T03:04:05Z")),
            deleted_at: None,
        }
    }

    /// The `page_link` `number` to `page`, under `parent` at `lft`.
    fn page_item(number: u32, page: i64, parent: Option<u32>, lft: Option<u32>) -> LegacyMenuItem {
        LegacyMenuItem {
            kind: Some("page_link".to_owned()),
            link: None,
            page_id: Some(page),
            ..item(number, parent, lft)
        }
    }

    /// The menu of `rows` over a source with the pages 1 to 9, in a dry run.
    fn menu(rows: &[LegacyMenuItem]) -> Result<Menu, MenuRefusal> {
        menu_in(Mode::DryRun, rows)
    }

    /// The menu of `rows` over a source with the pages 1 to 9, in `mode`.
    fn menu_in(mode: Mode, rows: &[LegacyMenuItem]) -> Result<Menu, MenuRefusal> {
        Menu::new(rows, &(1..=9).collect(), mode)
    }

    /// The items of `menu` that are left out while every page is imported.
    fn left_out(menu: &Menu) -> BTreeSet<NonZeroU32> {
        menu.left_out(&[]).into_iter().map(|(id, _)| id).collect()
    }

    /// Every item of `menu` that is written, as its id, its parent and its
    /// position, in the order in which the writer gets them.
    fn placed(menu: &Menu) -> Vec<(u32, Option<u32>, i32)> {
        menu.placed(&left_out(menu))
            .into_iter()
            .map(|(item, place)| {
                assert_eq!(item.id, place.id);
                let parent = place.parent.map(NonZeroU32::get);
                (place.id.get(), parent, place.position)
            })
            .collect()
    }

    /// The items of `menu` that are left out, each with the text of its rule,
    /// in the order in which the writer gets them.
    ///
    /// - `refused_pages`: the ids of the pages that a dry run left out.
    fn refusals(menu: &Menu, refused_pages: &[i64]) -> Vec<(u32, String)> {
        let refused_pages: Vec<RowRefusal> = refused_pages
            .iter()
            .map(|page| RowRefusal {
                table: "pages",
                key: RowKey::id(*page),
                rule: TargetRule::Field(FieldError::new("title", FieldRule::Required)),
            })
            .collect();
        menu.left_out(&refused_pages)
            .into_iter()
            .map(|(id, rule)| (id.get(), rule.to_string()))
            .collect()
    }

    /// What a menu that `mode` refuses names: the rules with the ids under
    /// each.
    fn refused(mode: Mode, rows: &[LegacyMenuItem]) -> Vec<(MenuRule, Vec<u32>)> {
        menu_in(mode, rows)
            .expect_err("a refused menu")
            .iter()
            .map(|(rule, ids)| (rule, ids.iter().map(|id| id.get()).collect()))
            .collect()
    }

    /// The menu of the order tests, as the source stores it: the physical
    /// order is neither the id order nor its reverse, and an item stands
    /// before its parent.
    fn stored_rows() -> Vec<LegacyMenuItem> {
        vec![
            page_item(37, 4, Some(20), None),
            item(12, Some(20), Some(9)),
            item(20, None, Some(6)),
            item(31, Some(20), None),
            item(10, None, Some(2)),
            item(35, Some(20), None),
            item(11, Some(10), Some(5)),
            item(13, Some(20), Some(7)),
            item(36, None, None),
            item(14, Some(10), Some(3)),
        ]
    }

    #[test]
    fn items_without_a_place_come_first_as_stored_and_the_others_by_lft() {
        let menu = menu(&stored_rows()).expect("a menu");
        assert_eq!(
            placed(&menu),
            [
                // The top level: 36 has no `lft`, then 10 (2) and 20 (6).
                (36, None, 0),
                (10, None, 1),
                (20, None, 2),
                // Under 10, by `lft` and not by id or storage.
                (14, Some(10), 0),
                (11, Some(10), 1),
                // Under 20: 37, 31 and 35 as they are stored, then 13 (7)
                // and 12 (9).
                (37, Some(20), 0),
                (31, Some(20), 1),
                (35, Some(20), 2),
                (13, Some(20), 3),
                (12, Some(20), 4),
            ]
        );
    }

    #[test]
    fn the_order_follows_the_storage_and_nothing_else() {
        // The same rows with 31 and 37 swapped in storage.
        let mut rows = stored_rows();
        rows.swap(0, 3);
        let menu = menu(&rows).expect("a menu");
        let under_20: Vec<u32> = placed(&menu)
            .into_iter()
            .filter(|(_, parent, _)| *parent == Some(20))
            .map(|(id, ..)| id)
            .collect();
        assert_eq!(under_20, [31, 37, 35, 13, 12]);
    }

    #[test]
    fn an_empty_menu_has_only_an_empty_top_level() {
        let menu = menu(&[]).expect("a menu");
        assert_eq!(menu.left_out(&[]), Vec::new());
        assert_eq!(menu.placed(&BTreeSet::new()), Vec::new());
        assert_eq!(
            menu.levels(&BTreeMap::new(), &BTreeSet::new()),
            [Level {
                parent: None,
                unpositioned: Vec::new(),
                numbered: Vec::new(),
                paths: Vec::new(),
            }]
        );
    }

    #[test]
    fn a_level_names_the_pages_of_its_items_without_a_place() {
        let path = |slug: &str| PublicPath::Page(PageSlug::new(slug).expect("a slug"));
        let menu = menu(&[
            page_item(5, 3, None, None),
            item(6, None, None),
            page_item(4, 2, None, None),
            page_item(3, 1, None, Some(2)),
        ])
        .expect("a menu");
        let paths = BTreeMap::from([(1, path("egy")), (2, path("ketto")), (3, path("harom"))]);
        let top = menu.levels(&paths, &BTreeSet::new()).remove(0);
        assert_eq!(top.parent, None);
        assert_eq!(top.unpositioned, [id(5), id(6), id(4)]);
        // 6 links no page, and 3 has a place.
        assert_eq!(top.paths, [path("harom"), path("ketto")]);
        // An item that is left out stays in the list that an entry signs, and
        // its page needs no look.
        let top = menu.levels(&paths, &BTreeSet::from([id(5)])).remove(0);
        assert_eq!(top.unpositioned, [id(5), id(6), id(4)]);
        assert_eq!(top.paths, [path("ketto")]);
    }

    /// The top-level item `number` of the kind `kind` with `link` and no page.
    fn of_kind(number: u32, kind: Option<&str>, link: Option<&str>) -> LegacyMenuItem {
        LegacyMenuItem {
            kind: kind.map(ToOwned::to_owned),
            link: link.map(ToOwned::to_owned),
            ..item(number, None, Some(10 * number))
        }
    }

    #[test]
    fn a_rule_about_the_place_names_each_row_that_breaks_it() {
        let deleted = LegacyMenuItem {
            deleted_at: Some(snapshot()),
            ..item(2, None, Some(4))
        };
        let cases = [
            (vec![deleted], MenuRule::DeletedAt, vec![2]),
            (vec![item(3, Some(3), None)], MenuRule::Cycle, vec![3]),
            (
                // 5 hangs below the cycle of 3 and 4 and is not on it.
                vec![
                    item(3, Some(4), None),
                    item(4, Some(3), None),
                    item(5, Some(4), None),
                ],
                MenuRule::Cycle,
                vec![3, 4],
            ),
            (
                vec![
                    item(9, Some(4), None),
                    item(4, Some(3), None),
                    item(3, None, None),
                    item(8, Some(9), None),
                ],
                MenuRule::Depth,
                vec![9, 8],
            ),
            (
                vec![
                    item(3, None, Some(7)),
                    item(4, Some(3), Some(7)),
                    item(6, None, Some(7)),
                    item(5, None, Some(8)),
                ],
                // 4 has another parent, so its order beside them is known.
                MenuRule::SharedLft,
                vec![3, 6],
            ),
        ];
        for (rows, rule, ids) in cases {
            for mode in [Mode::DryRun, Mode::Apply] {
                assert_eq!(refused(mode, &rows), [(rule, ids.clone())], "{rule:?}");
            }
            assert_eq!(rule.constraint(), None, "{rule:?}");
        }
    }

    /// ADR 0139 (D402): in a dry run, an item that points at nothing refuses
    /// only its row, by the target's own constraint, and takes the items under
    /// it with it. The other items stand as they do in a source without it.
    /// `apply` takes no such menu, and names the item under each rule that it
    /// breaks, and not the one under it, which breaks none.
    #[test]
    fn an_item_that_points_at_nothing_is_left_out_of_a_dry_run_and_stops_apply() {
        let no_parent = "FOREIGN KEY menu_items_parent_id_fkey";
        let no_page = "FOREIGN KEY menu_items_page_id_fkey";
        let page_is_null = "CHECK menu_items_page_link_has_page";
        let with_link = "CHECK menu_items_other_kinds_have_link";
        let linked = |page, link: &str| LegacyMenuItem {
            link: Some(link.to_owned()),
            ..page_item(3, page, None, None)
        };
        let null_page = LegacyMenuItem {
            page_id: None,
            ..page_item(3, 1, None, None)
        };
        let only = |rule| vec![(rule, vec![3])];
        for (broken, rule, stops) in [
            (item(3, Some(8), None), no_parent, only(MenuRule::Parent)),
            (page_item(3, 10, None, None), no_page, only(MenuRule::Page)),
            (null_page, page_is_null, only(MenuRule::NoPage)),
            (
                linked(1, "/titkos"),
                with_link,
                only(MenuRule::LinkOfPageLink),
            ),
            // An empty text is a value that the import would lose.
            (linked(1, ""), with_link, only(MenuRule::LinkOfPageLink)),
            // One rule about the page is enough to find the row.
            (
                linked(10, "/titkos"),
                with_link,
                only(MenuRule::LinkOfPageLink),
            ),
            // The item's own rule comes first, then its parent.
            (
                page_item(3, 10, Some(8), None),
                no_page,
                vec![(MenuRule::Parent, vec![3]), (MenuRule::Page, vec![3])],
            ),
        ] {
            let rows = [
                item(4, Some(3), None),
                item(5, None, None),
                broken.clone(),
                item(6, None, None),
                item(7, Some(5), Some(2)),
            ];
            assert_eq!(refused(Mode::Apply, &rows), stops, "{broken:?}");
            let menu = menu(&rows).expect("a dry run takes the menu");
            assert_eq!(
                refusals(&menu, &[]),
                [(3, rule.to_owned()), (4, no_parent.to_owned())],
                "{broken:?}"
            );
            assert_eq!(
                placed(&menu),
                [(5, None, 0), (6, None, 1), (7, Some(5), 0)],
                "{broken:?}"
            );
        }
    }

    /// ADR 0139, ADR 0018 §3.6: `apply` stops before the first table at a row
    /// that points at nothing also where a rule of a save refuses it first, and
    /// at no other row that such a rule refuses.
    #[test]
    fn apply_takes_a_menu_whose_only_broken_rows_are_those_of_a_save() {
        let blank = |row| LegacyMenuItem {
            name: " ".to_owned(),
            ..row
        };
        let rows = [
            blank(item(3, None, Some(1))),
            of_kind(4, None, Some("/proba")),
            of_kind(5, Some("internal_link"), Some("proba")),
            item(6, Some(3), None),
        ];
        assert_eq!(menu_in(Mode::Apply, &rows), menu(&rows));
        assert_eq!(
            refused(
                Mode::Apply,
                &[
                    blank(item(3, Some(8), None)),
                    blank(page_item(4, 10, None, None))
                ]
            ),
            [(MenuRule::Parent, vec![3]), (MenuRule::Page, vec![4])]
        );
    }

    /// Nobody can tell the level of an item under a missing parent, so the
    /// whole branch is left out, and the row that the editors can fix is named
    /// first.
    #[test]
    fn a_branch_without_a_root_is_left_out_whole_and_from_its_top() {
        let menu = menu(&[
            item(7, Some(6), Some(3)),
            item(6, Some(5), Some(2)),
            item(5, Some(77), Some(1)),
            item(4, None, Some(1)),
        ])
        .expect("the shape of the menu is sound");
        let no_parent = || "FOREIGN KEY menu_items_parent_id_fkey".to_owned();
        assert_eq!(
            refusals(&menu, &[]),
            [(5, no_parent()), (6, no_parent()), (7, no_parent())]
        );
        assert_eq!(placed(&menu), [(4, None, 0)]);
    }

    /// ADR 0047 §2: a page that a dry run left out is not there for the menu.
    #[test]
    fn a_refused_page_leaves_out_its_items_and_no_other() {
        let menu = menu(&[
            page_item(3, 4, None, Some(1)),
            page_item(5, 6, None, Some(2)),
            item(6, Some(3), None),
            // The id of a page means nothing on another kind.
            LegacyMenuItem {
                page_id: Some(4),
                ..item(7, None, Some(3))
            },
        ])
        .expect("a menu");
        assert_eq!(refusals(&menu, &[]), []);
        assert_eq!(refusals(&menu, &[8]), []);
        assert_eq!(
            refusals(&menu, &[4]),
            [
                (3, "FOREIGN KEY menu_items_page_id_fkey".to_owned()),
                (6, "FOREIGN KEY menu_items_parent_id_fkey".to_owned()),
            ]
        );
    }

    /// ADR 0047 §2, data-migration.md §4.3: the kind and the link are the
    /// row's own, so the menu is taken and only the row is refused, by the
    /// rule that names what is wrong and never the value.
    #[test]
    fn a_kind_or_a_link_that_no_save_takes_refuses_only_its_row() {
        let internal = Some("internal_link");
        let external = Some("external_link");
        let no_kind = "NOT NULL kind";
        let unknown = "CHECK menu_items_kind_known";
        let missing = "field rule: link is required, but it is empty or only white space";
        let no_path = "legacy form rule: link is not a path of the site that starts with a single \
                       / and holds no white space or control character";
        let no_address = "legacy form rule: link is not an absolute http or https address with a \
                          host and without white space";
        for (kind, link, rule) in [
            (None, Some("/titkos"), no_kind),
            (Some("Page_link"), None, unknown),
            (Some(""), None, unknown),
            (Some("titkos"), Some("/titkos"), unknown),
            (internal, None, missing),
            (internal, Some(""), missing),
            (internal, Some(" \u{a0}"), missing),
            (internal, Some("titkos"), no_path),
            (internal, Some("//example.org/titkos"), no_path),
            (internal, Some(" /titkos"), no_path),
            (internal, Some("https://example.org/titkos"), no_path),
            (external, None, missing),
            (external, Some("/titkos"), no_address),
            (external, Some("ftp://example.org/titkos"), no_address),
            (external, Some("https://example.org/titkos "), no_address),
        ] {
            let menu = menu(&[
                of_kind(3, kind, link),
                item(4, Some(3), None),
                item(5, None, Some(50)),
            ])
            .expect("the shape of the menu is sound");
            // The item under it breaks no rule of its own; its parent is not
            // there.
            assert!(menu.items()[1].import().is_ok());
            assert_eq!(
                refusals(&menu, &[]),
                [
                    (3, rule.to_owned()),
                    (4, "FOREIGN KEY menu_items_parent_id_fkey".to_owned()),
                ],
                "{kind:?} {link:?}"
            );
            assert_eq!(placed(&menu), [(5, None, 0)]);
        }
        // A save looks at the name first.
        let blank = LegacyMenuItem {
            name: " ".to_owned(),
            ..of_kind(3, None, None)
        };
        assert_eq!(
            menu(&[blank]).expect("a menu").items()[0].import(),
            Err(TargetRule::Field(FieldError::new(
                NAME_FIELD,
                FieldRule::Required
            )))
        );
    }

    #[test]
    fn a_refused_item_loses_a_page_id_only_where_its_kind_links_no_page() {
        let with_page = |row| LegacyMenuItem {
            page_id: Some(4),
            ..row
        };
        let menu = menu(&[
            with_page(of_kind(3, Some("internal_link"), Some("proba"))),
            with_page(of_kind(4, None, Some("/proba"))),
            with_page(of_kind(5, Some("proba"), Some("/proba"))),
        ])
        .expect("a menu");
        assert_eq!(
            MenuPart::new(&menu, &left_out(&menu)).cleared_page_ids,
            [id(3)]
        );
    }

    #[test]
    fn two_items_of_one_level_without_a_place_share_no_lft() {
        assert!(menu(&[item(3, None, None), item(4, None, None)]).is_ok());
    }

    #[test]
    fn a_refusal_names_every_broken_rule_and_no_value() {
        let rows = [
            LegacyMenuItem {
                name: "titkos név".to_owned(),
                link: Some("titkos link".to_owned()),
                deleted_at: Some(snapshot()),
                ..item(3, Some(3), None)
            },
            // A dry run refuses only the row, so there it is no reason to stop.
            item(4, Some(77), None),
        ];
        let both = "refusing to import: `menu_items` holds rows that the menu cannot take \
                    (data-migration.md §6.11, §4.2). The editors fix the items in the current \
                    admin before the final dump, or the importer gets a rule for them. Never edit \
                    the legacy database (ADR 0017 §4):\n\
                    - `deleted_at` is not NULL: `menu_items` id 3\n\
                    - the item is its own parent or stands under itself: `menu_items` id 3";
        let message = |mode| menu_in(mode, &rows).expect_err("refused").to_string();
        assert_eq!(message(Mode::DryRun), both);
        assert_eq!(
            message(Mode::Apply),
            format!(
                "{both}\n- `parent_id` names no menu item (FOREIGN KEY \
                 menu_items_parent_id_fkey): `menu_items` id 4"
            )
        );
        for (rule, text) in [
            (
                MenuRule::Depth,
                "the item is on a level below the 2 that the menu has",
            ),
            (
                MenuRule::SharedLft,
                "`lft` is also the `lft` of another item under the same parent, so the order of \
                 the two is not known",
            ),
            (
                MenuRule::Page,
                "a `page_link` whose `page_id` names no page (FOREIGN KEY menu_items_page_id_fkey)",
            ),
            (
                MenuRule::NoPage,
                "a `page_link` without a `page_id` (CHECK menu_items_page_link_has_page)",
            ),
            (
                MenuRule::LinkOfPageLink,
                "a `page_link` with a `link` (CHECK menu_items_other_kinds_have_link)",
            ),
        ] {
            assert_eq!(rule.to_string(), text, "{rule:?}");
        }
    }

    #[test]
    fn a_kind_keeps_its_own_target_and_loses_the_other() {
        let rows = [
            page_item(3, 4, None, Some(1)),
            // The page 77 is not there, which means nothing here.
            LegacyMenuItem {
                page_id: Some(77),
                ..item(4, None, Some(2))
            },
            LegacyMenuItem {
                kind: Some("external_link".to_owned()),
                link: Some("https://example.org/proba".to_owned()),
                page_id: Some(4),
                ..item(5, None, Some(3))
            },
            item(6, None, Some(4)),
        ];
        let menu = menu(&rows).expect("a menu");
        let imported: Vec<MenuItemRevision> = menu
            .items()
            .iter()
            .map(|item| item.import().expect("imported").0)
            .collect();
        let revision = |number: u32, kind: &str, page_id, link: Option<&str>| MenuItemRevision {
            name: format!("Próbapont {number}"),
            kind: kind.to_owned(),
            page_id,
            link: link.map(ToOwned::to_owned),
        };
        assert_eq!(
            imported,
            [
                revision(3, "page_link", Some(4), None),
                revision(4, "internal_link", None, Some("/proba/4")),
                revision(5, "external_link", None, Some("https://example.org/proba")),
                revision(6, "internal_link", None, Some("/proba/6")),
            ]
        );
        let part = MenuPart::new(&menu, &BTreeSet::new());
        assert_eq!(part.cleared_page_ids, [id(4), id(5)]);
    }

    #[test]
    fn a_blank_name_refuses_its_row_and_long_texts_are_only_reported() {
        let only = |row: LegacyMenuItem| menu(&[row]).expect("a menu").items()[0].import();
        for name in ["", " \u{a0}\n"] {
            assert_eq!(
                only(LegacyMenuItem {
                    name: name.to_owned(),
                    ..item(3, None, None)
                }),
                Err(TargetRule::Field(FieldError::new(
                    NAME_FIELD,
                    FieldRule::Required
                ))),
                "{name:?}"
            );
        }
        let name = " ő".repeat(NAME_MAX_CHARS);
        let link = format!("/{}", "a".repeat(LINK_MAX_CHARS));
        let (imported, exempted) = only(LegacyMenuItem {
            name: name.clone(),
            link: Some(link.clone()),
            ..item(3, None, None)
        })
        .expect("imported");
        // Whole and untrimmed; the length is the one that a save counts.
        assert_eq!((&imported.name, imported.link), (&name, Some(link)));
        let over = |field, chars, max| ExemptedRow {
            key: RowKey::id(3),
            field,
            exemption: Exemption::LengthLimit { chars, max },
        };
        assert_eq!(
            exempted,
            [over(NAME_FIELD, 199, 100), over(LINK_FIELD, 256, 255)]
        );
        // At the limits, nothing.
        let (_, exempted) = only(LegacyMenuItem {
            name: "ő".repeat(NAME_MAX_CHARS),
            link: Some(format!("/{}", "a".repeat(LINK_MAX_CHARS - 1))),
            ..item(3, None, None)
        })
        .expect("imported");
        assert_eq!(exempted, Vec::new());
    }

    #[test]
    fn the_cells_hold_the_position_and_a_null_time_is_the_runs() {
        let menu = menu(&[
            item(2, None, Some(1)),
            LegacyMenuItem {
                updated_at: None,
                ..page_item(3, 4, Some(2), None)
            },
        ])
        .expect("a menu");
        let linked = &menu.items()[1];
        let (imported, _) = linked.import().expect("imported");
        let place = PlacedItem {
            id: linked.id,
            parent: Some(id(2)),
            position: 5,
        };
        assert_eq!(
            row_by_column(
                &DIGESTS,
                linked.expected_cells(&imported, place, snapshot())
            ),
            [
                ("id", DigestValue::Integer(3).into()),
                ("name", DigestValue::text("Próbapont 3").into()),
                ("kind", DigestValue::text("page_link").into()),
                ("page_id", DigestValue::Integer(4).into()),
                ("link", DigestValue::Null.into()),
                ("parent_id", DigestValue::Integer(2).into()),
                ("position", DigestValue::Integer(5).into()),
                (
                    "created_at",
                    DigestValue::Instant(instant("2019-03-04T05:06:07Z")).into()
                ),
                ("updated_at", ExpectedCell::snapshot_at(snapshot())),
            ]
        );
        assert_eq!(
            linked.expected_times(snapshot()),
            [
                SourceTime::Instant(instant("2019-03-04T05:06:07Z")),
                SourceTime::Instant(snapshot()),
            ]
        );
        assert_eq!(MenuPart::new(&menu, &BTreeSet::new()).null_instants, 1);
    }

    /// `[[menu_unpositioned]]` entries that sign `order` under `parent`.
    fn signed(levels: &[(Option<u32>, &[u32])]) -> ResolutionFile {
        let entries: Vec<String> = levels
            .iter()
            .map(|(parent, order)| {
                let parent = parent.map_or("\"none\"".to_owned(), |id| id.to_string());
                let mut expected = order.to_vec();
                expected.sort_unstable();
                format!(
                    "[[menu_unpositioned]]\nparent_id = {parent}\nexpect_null_lft = \
                     {expected:?}\nserved_order = {order:?}\n"
                )
            })
            .collect();
        parse(&format!("version = 1\n{}", entries.concat())).expect("a valid synthetic file")
    }

    /// The entries that sign every level of `menu` as the source stores it.
    fn signed_as_stored(menu: &Menu) -> ResolutionFile {
        let levels: Vec<(Option<u32>, Vec<u32>)> = menu
            .levels(&BTreeMap::new(), &BTreeSet::new())
            .into_iter()
            .filter(|level| !level.unpositioned.is_empty())
            .map(|level| {
                (
                    level.parent.map(NonZeroU32::get),
                    level.unpositioned.iter().map(|id| id.get()).collect(),
                )
            })
            .collect();
        let entries: Vec<(Option<u32>, &[u32])> = levels
            .iter()
            .map(|(parent, order)| (*parent, order.as_slice()))
            .collect();
        signed(&entries)
    }

    /// The outcome of D9 over `menu` with `file`: what the detector decided,
    /// or the problem at which `apply` stopped.
    fn judged(
        menu: &Menu,
        file: &ResolutionFile,
        mode: Mode,
    ) -> Result<Decisions<Vec<NonZeroU32>>, String> {
        judged_into(menu, file, mode, &mut DefectsPart::default())
    }

    /// [`judged`], whose records go into `part`.
    fn judged_into(
        menu: &Menu,
        file: &ResolutionFile,
        mode: Mode,
        part: &mut DefectsPart,
    ) -> Result<Decisions<Vec<NonZeroU32>>, String> {
        let left_out = left_out(menu);
        let levels = menu.levels(&BTreeMap::new(), &left_out);
        DefectDetector::new(mode, file)
            .run(&Unpositioned { left_out }, &levels, part)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn d9_needs_the_exact_order_of_every_level_without_places() {
        let menu = menu(&stored_rows()).expect("a menu");
        let top: (Option<u32>, &[u32]) = (None, &[36]);
        let right = signed(&[top, (Some(20), &[37, 31, 35])]);
        let decisions = judged(&menu, &right, Mode::Apply).expect("signed");
        assert_eq!(
            decisions.resolution(&Subject::MenuLevel(Some(id(20)))),
            Some(&vec![id(37), id(31), id(35)])
        );
        for (what, file) in [
            ("another order", signed(&[top, (Some(20), &[31, 37, 35])])),
            ("no entry for 20", signed(&[top])),
            ("an item less", signed(&[top, (Some(20), &[37, 31])])),
            (
                "an item that has a place now",
                signed(&[top, (Some(20), &[37, 31, 35, 13])]),
            ),
            (
                "a level that has every place now",
                signed(&[top, (Some(20), &[37, 31, 35]), (Some(10), &[14])]),
            ),
            (
                "a parent that is not there",
                signed(&[top, (Some(20), &[37, 31, 35]), (Some(77), &[78])]),
            ),
        ] {
            let error = judged(&menu, &file, Mode::Apply).expect_err(what);
            assert!(error.contains("D9"), "{what}: {error}");
            // A dry run goes on, with the source's order.
            let decisions = judged(&menu, &file, Mode::DryRun).expect(what);
            assert_eq!(
                decisions.resolution(&Subject::MenuLevel(Some(id(20)))),
                Some(&vec![id(37), id(31), id(35)]),
                "{what}"
            );
        }
    }

    /// ADR 0139: a broken item without a place is still in the source, so the
    /// entries that were signed hold and make no second problem, while nothing
    /// asks the editors to order it: neither the rows nor the order of the
    /// record names it. A level of which nothing is left has a record without
    /// rows, which the sheet leaves out.
    #[test]
    fn d9_takes_the_signed_order_and_names_no_item_that_is_left_out() {
        let mut rows = stored_rows();
        for row in &mut rows {
            // 36 is alone on its level, and 31 stands between 37 and 35.
            if [31, 36].contains(&row.id.get()) {
                row.kind = Some("page_link".to_owned());
                row.page_id = Some(77);
                row.link = None;
            }
        }
        let menu = menu(&rows).expect("the shape of the menu is sound");
        let file = signed(&[(None, &[36]), (Some(20), &[37, 31, 35])]);
        let shown = |order: &[u32]| Value::ServedOrder(order.iter().copied().map(id).collect());
        for (what, file, outcome) in [
            ("signed", file, DefectOutcome::Covered),
            (
                "not signed",
                ResolutionFile::default(),
                DefectOutcome::Uncovered,
            ),
        ] {
            let mut part = DefectsPart::default();
            let decisions =
                judged_into(&menu, &file, Mode::DryRun, &mut part).expect("a dry run goes on");
            let records: Vec<&DefectRecord> = part.records().iter().collect();
            let [top, under] = records[..] else {
                panic!("{what}: two levels: {records:?}");
            };
            assert_eq!((top.outcome, under.outcome), (outcome, outcome), "{what}");
            // What the source holds, which an entry signs.
            assert_eq!(top.found, Some(shown(&[36])), "{what}");
            assert_eq!(under.found, Some(shown(&[37, 31, 35])), "{what}");
            // What the editors look at.
            assert_eq!(top.rows, [], "{what}");
            assert_eq!(under.rows, [id(37), id(35)], "{what}");
            assert_eq!(under.proposed, Some(shown(&[37, 35])), "{what}");
            // And what the run writes, over which V9 passes.
            assert_eq!(
                decisions.resolution(&Subject::MenuLevel(Some(id(20)))),
                Some(&vec![id(37), id(35)]),
                "{what}"
            );
            assert_eq!(
                verify_order(&menu, &decisions, &reported(&menu), &read_back(&menu)),
                Ok(()),
                "{what}"
            );
        }
        let part = MenuPart::new(&menu, &left_out(&menu));
        assert_eq!(
            resolved(&part.unpositioned),
            ResolvedIds::from([(DefectId::D9, BTreeSet::from([35, 37]))])
        );
    }

    #[test]
    fn the_activity_entry_gets_every_item_that_d9_places() {
        let resolved_of = |rows: &[LegacyMenuItem]| {
            let menu = menu(rows).expect("a menu");
            resolved(&MenuPart::new(&menu, &left_out(&menu)).unpositioned)
        };
        assert_eq!(
            resolved_of(&stored_rows()),
            ResolvedIds::from([(DefectId::D9, BTreeSet::from([31, 35, 36, 37]))])
        );
        assert_eq!(resolved_of(&[item(3, None, Some(1))]), ResolvedIds::new());
    }

    #[test]
    fn the_part_lists_the_items_without_a_place_by_level() {
        let part = MenuPart::new(&menu(&stored_rows()).expect("a menu"), &BTreeSet::new());
        let listed: Vec<(u32, Option<u32>, i32)> = part
            .unpositioned
            .iter()
            .map(|item| {
                (
                    item.id.get(),
                    item.parent.map(NonZeroU32::get),
                    item.position,
                )
            })
            .collect();
        assert_eq!(
            listed,
            [
                (36, None, 0),
                (37, Some(20), 0),
                (31, Some(20), 1),
                (35, Some(20), 2)
            ]
        );
        assert_eq!(part.v9, CheckOutcome::NotRun);
    }

    /// The menu as V9 reads it back: each item with its parent, by position.
    fn read_back(menu: &Menu) -> Vec<(i64, Option<i64>)> {
        placed(menu)
            .into_iter()
            .map(|(id, parent, _)| (id.into(), parent.map(i64::from)))
            .collect()
    }

    /// The refusals of `menu`'s items that a dry run reports.
    fn reported(menu: &Menu) -> Vec<RowRefusal> {
        menu.left_out(&[])
            .into_iter()
            .map(|(id, rule)| RowRefusal {
                table: LEGACY_TABLE,
                key: RowKey::id(id.get().into()),
                rule,
            })
            .collect()
    }

    #[test]
    fn v9_names_every_level_that_is_not_in_the_served_order() {
        let menu = menu(&stored_rows()).expect("a menu");
        let file = signed(&[(None, &[36]), (Some(20), &[37, 31, 35])]);
        let decisions = judged(&menu, &file, Mode::Apply).expect("signed");
        let right = read_back(&menu);
        assert_eq!(verify_order(&menu, &decisions, &[], &right), Ok(()));

        // Two swapped, one gone, and one that no legacy row is.
        let mut wrong = right.clone();
        wrong.swap(3, 4);
        wrong.retain(|(id, _)| *id != 35);
        wrong.push((99, Some(31)));
        let error = verify_order(&menu, &decisions, &[], &wrong).expect_err("V9 failed");
        assert_eq!(
            error.to_string(),
            "refusing to import: V9 failed, the stored menu is not in the served order: the items \
             under 10 are 11, 14, expected 14, 11; the items under 20 are 37, 31, 13, 12, \
             expected 37, 31, 35, 13, 12; the items under 31 are 99, expected none \
             (data-migration.md §10, §6.11)"
        );
    }

    #[test]
    fn v9_does_not_expect_a_refused_row() {
        let menu = menu(&stored_rows()).expect("a menu");
        let decisions =
            judged(&menu, &ResolutionFile::default(), Mode::DryRun).expect("a dry run goes on");
        let refusal = RowRefusal {
            table: LEGACY_TABLE,
            key: RowKey::id(31),
            rule: TargetRule::Field(FieldError::new(NAME_FIELD, FieldRule::Required)),
        };
        let mut stored = read_back(&menu);
        stored.retain(|(id, _)| *id != 31);
        assert_eq!(verify_order(&menu, &decisions, &[refusal], &stored), Ok(()));
        assert!(verify_order(&menu, &decisions, &[], &stored).is_err());
    }

    /// The rows of any menu of at most two levels, every value in order, as
    /// any storage holds them: up to four items on the top level and up to
    /// eight under them, each without `lft` or with one of its own.
    fn any_rows() -> impl Strategy<Value = Vec<LegacyMenuItem>> {
        (1_usize..=4, 0_usize..=8)
            .prop_flat_map(|(roots, children)| {
                let total = roots + children;
                (
                    Just(roots),
                    // The ids and the `lft`s are shuffled each by itself, so
                    // neither says anything about the storage.
                    Just((1..=total).collect::<Vec<_>>()).prop_shuffle(),
                    Just((1..=total).collect::<Vec<_>>()).prop_shuffle(),
                    proptest::collection::vec(any::<bool>(), total),
                    proptest::collection::vec(any::<proptest::sample::Index>(), total),
                    Just((0..total).collect::<Vec<_>>()).prop_shuffle(),
                )
            })
            .prop_map(|(roots, ids, lfts, numbered, parents, storage)| {
                let number = |at: usize| u32::try_from(at).expect("small");
                storage
                    .into_iter()
                    .map(|at| {
                        let parent = (at >= roots).then(|| number(ids[parents[at].index(roots)]));
                        item(
                            number(ids[at]),
                            parent,
                            numbered[at].then(|| number(lfts[at])),
                        )
                    })
                    .collect()
            })
    }

    /// The rows of [`any_rows`], and the same rows with some of them broken in
    /// one of the ways that refuse a single row.
    fn any_broken_rows() -> impl Strategy<Value = (Vec<LegacyMenuItem>, Vec<LegacyMenuItem>)> {
        any_rows()
            .prop_flat_map(|rows| {
                let ways =
                    proptest::collection::vec(proptest::option::weighted(0.3, 0..6), rows.len());
                (Just(rows), ways)
            })
            .prop_map(|(rows, ways)| {
                let mut broken = rows.clone();
                for (row, way) in broken.iter_mut().zip(ways) {
                    match way {
                        None => {}
                        Some(0) => row.parent_id = Some(1_000),
                        Some(1) => row.name = " ".to_owned(),
                        Some(2) => row.kind = None,
                        // A `page_link` with a link, to a page that is not
                        // there, and to none.
                        Some(way) => {
                            row.kind = Some("page_link".to_owned());
                            row.page_id = (way < 5).then_some(1_000);
                            row.link = row.link.take().filter(|_| way == 3);
                        }
                    }
                }
                (rows, broken)
            })
    }

    /// Any legacy items whose parents, places and `deleted_at` nobody
    /// checked, with distinct ids.
    fn any_tangle() -> impl Strategy<Value = Vec<LegacyMenuItem>> {
        proptest::collection::btree_map(
            1_u32..12,
            (
                proptest::option::of(1_u32..14),
                proptest::option::of(1_u32..6),
                proptest::bool::weighted(0.1),
            ),
            0..8,
        )
        .prop_map(|rows| {
            rows.into_iter()
                .map(|(id, (parent, lft, deleted))| LegacyMenuItem {
                    deleted_at: deleted.then(snapshot),
                    ..item(id, parent, lft)
                })
                .collect()
        })
    }

    proptest! {
        /// The order rule, pair by pair: of two siblings, the one without
        /// `lft` comes first, two without it stand as they are stored, and
        /// two with it by `lft`. The positions of a level are 0 to n-1, every
        /// row has exactly one, and a parent comes before its children.
        #[test]
        fn siblings_stand_as_the_live_site_serves_them(rows in any_rows()) {
            let menu = Menu::new(&rows, &BTreeSet::new(), Mode::Apply).expect("a menu");
            prop_assert_eq!(menu.left_out(&[]), Vec::new());
            let placed = placed(&menu);
            let ids = |mut ids: Vec<u32>| {
                ids.sort_unstable();
                ids
            };
            prop_assert_eq!(
                ids(placed.iter().map(|(id, ..)| *id).collect()),
                ids(rows.iter().map(|row| row.id.get()).collect())
            );
            let stored_at = |id: u32| rows.iter().position(|row| row.id.get() == id).expect("a row");
            for (at, (first, parent, position)) in placed.iter().enumerate() {
                let siblings = placed.iter().filter(|(_, other, _)| other == parent);
                let before = siblings.clone().filter(|(_, _, other)| other < position).count();
                prop_assert_eq!(usize::try_from(*position), Ok(before));
                if let Some(parent) = parent {
                    prop_assert!(placed[..at].iter().any(|(id, ..)| id == parent));
                }
                for (second, _, later) in siblings.filter(|(_, _, other)| other > position) {
                    let (first, second) = (stored_at(*first), stored_at(*second));
                    let in_order = match (rows[first].lft, rows[second].lft) {
                        (None, None) => first < second,
                        (None, Some(_)) => true,
                        (Some(_), None) => false,
                        (Some(first), Some(second)) => first < second,
                    };
                    prop_assert!(in_order, "{} before {}", position, later);
                }
            }
        }

        /// The menu that the step places passes V9 with the source's order,
        /// signed or proposed, and any other order of one of its levels
        /// fails it.
        #[test]
        fn v9_accepts_the_served_order_only(
            rows in any_rows(),
            one in any::<proptest::sample::Index>(),
            other in any::<proptest::sample::Index>(),
        ) {
            let menu = Menu::new(&rows, &BTreeSet::new(), Mode::Apply).expect("a menu");
            let proposed = judged(&menu, &ResolutionFile::default(), Mode::DryRun)
                .expect("a dry run goes on");
            let stored = read_back(&menu);
            prop_assert_eq!(verify_order(&menu, &proposed, &[], &stored), Ok(()));

            let decided = judged(&menu, &signed_as_stored(&menu), Mode::Apply);
            prop_assert_eq!(decided.map(|signed| verify_order(&menu, &signed, &[], &stored)), Ok(Ok(())));

            let (one, other) = (one.index(stored.len()), other.index(stored.len()));
            let mut swapped = stored.clone();
            swapped.swap(one, other);
            let same_level = stored[one].1 == stored[other].1;
            if one != other && same_level {
                prop_assert!(verify_order(&menu, &proposed, &[], &swapped).is_err());
            }
            let mut without = stored.clone();
            without.remove(one);
            prop_assert!(verify_order(&menu, &proposed, &[], &without).is_err());
        }

        /// ADR 0139: a broken item is left out with the items under it, each
        /// named once and after the item that it stands under, and all the
        /// others stand in the order that they have in the sound menu, at 0 to
        /// n-1. Entries that sign the source's order hold as they do in
        /// `apply`, broken items included, and V9 passes. `apply` itself takes
        /// the same menu, unless an item points at nothing: then it names every
        /// such item, and no other.
        #[test]
        fn a_broken_item_leaves_the_others_in_their_order(
            (sound, broken) in any_broken_rows(),
        ) {
            let sound = Menu::new(&sound, &BTreeSet::new(), Mode::DryRun).expect("a menu");
            let menu = Menu::new(&broken, &BTreeSet::new(), Mode::DryRun)
                .expect("only rows are refused");
            let mut stops: BTreeMap<MenuRule, Vec<NonZeroU32>> = BTreeMap::new();
            for row in &broken {
                // The ways of `any_broken_rows` that are not a save's rules.
                let target = match (row.kind.as_deref(), &row.link, row.page_id) {
                    (Some("page_link"), Some(_), _) => Some(MenuRule::LinkOfPageLink),
                    (Some("page_link"), None, None) => Some(MenuRule::NoPage),
                    (Some("page_link"), None, Some(_)) => Some(MenuRule::Page),
                    _ => None,
                };
                let parent = (row.parent_id == Some(1_000)).then_some(MenuRule::Parent);
                for rule in parent.into_iter().chain(target) {
                    stops.entry(rule).or_default().push(row.id);
                }
            }
            match Menu::new(&broken, &BTreeSet::new(), Mode::Apply) {
                Ok(applied) => {
                    prop_assert_eq!(stops, BTreeMap::new());
                    prop_assert_eq!(&applied, &menu);
                }
                Err(refusal) => prop_assert_eq!(refusal.0, stops),
            }
            let refused: Vec<u32> =
                refusals(&menu, &[]).into_iter().map(|(id, _)| id).collect();
            let was_under: BTreeMap<u32, Option<u32>> =
                placed(&sound).into_iter().map(|(id, parent, _)| (id, parent)).collect();
            for row in &broken {
                let id = row.id.get();
                let by_itself = menu.items().iter().any(|item| item.id == row.id && item.import().is_err());
                let parent = was_under[&id].and_then(|parent| refused.iter().position(|id| *id == parent));
                let at = refused.iter().position(|refused| *refused == id);
                prop_assert_eq!(at.is_some(), by_itself || parent.is_some(), "{}", id);
                prop_assert_eq!(
                    refused.iter().filter(|refused| **refused == id).count(),
                    usize::from(at.is_some())
                );
                if !by_itself {
                    prop_assert!(parent <= at, "{} before its parent", id);
                }
            }

            let mut next: BTreeMap<Option<u32>, i32> = BTreeMap::new();
            let expected: Vec<(u32, Option<u32>, i32)> = placed(&sound)
                .into_iter()
                .filter(|(id, ..)| !refused.contains(id))
                .map(|(id, parent, _)| {
                    let position = next.entry(parent).or_default();
                    *position += 1;
                    (id, parent, *position - 1)
                })
                .collect();
            prop_assert_eq!(placed(&menu), expected);

            let decisions = judged(&menu, &signed_as_stored(&menu), Mode::Apply)
                .expect("signed as the source stores them");
            let stored = read_back(&menu);
            prop_assert_eq!(
                verify_order(&menu, &decisions, &reported(&menu), &stored),
                Ok(())
            );
        }

        /// Whatever the parents and places are, a menu that is taken has no
        /// item in the trash, no cycle, two levels at most and no shared `lft`,
        /// and leaves out exactly the items on a branch whose root is missing,
        /// of which `apply` takes none; and a refusal names rows for the reason
        /// that each has.
        #[test]
        fn only_a_sound_tree_is_taken(
            rows in any_tangle(),
            mode in proptest::sample::select(vec![Mode::DryRun, Mode::Apply]),
        ) {
            let by_id: BTreeMap<u32, &LegacyMenuItem> =
                rows.iter().map(|row| (row.id.get(), row)).collect();
            let parent = |row: &LegacyMenuItem| row.parent_id.and_then(|id| u32::try_from(id).ok());
            // The rows from the parent of `row` up, one step per row at most.
            let above = |row: &LegacyMenuItem| {
                std::iter::successors(parent(row), |id| by_id.get(id).copied().and_then(parent))
                    .take(rows.len() + 1)
                    .collect::<Vec<u32>>()
            };
            let mut expected: BTreeMap<MenuRule, Vec<NonZeroU32>> = BTreeMap::new();
            let mut rootless = BTreeSet::new();
            for row in &rows {
                let above = above(row);
                if above.iter().any(|id| !by_id.contains_key(id)) {
                    rootless.insert(row.id);
                }
                let cycle = above.contains(&row.id.get());
                let ends = above.iter().all(|id| by_id.contains_key(id)) && above.len() <= rows.len();
                let shared = row.lft.is_some()
                    && rows.iter().any(|other| {
                        other.id != row.id && other.lft == row.lft && other.parent_id == row.parent_id
                    });
                for (rule, broken) in [
                    (MenuRule::DeletedAt, row.deleted_at.is_some()),
                    (MenuRule::Cycle, cycle),
                    (MenuRule::Depth, ends && above.len() > 1),
                    (MenuRule::SharedLft, shared),
                    (
                        MenuRule::Parent,
                        mode == Mode::Apply
                            && parent(row).is_some_and(|parent| !by_id.contains_key(&parent)),
                    ),
                ] {
                    if broken {
                        expected.entry(rule).or_default().push(row.id);
                    }
                }
            }
            match Menu::new(&rows, &BTreeSet::new(), mode) {
                Ok(menu) => {
                    prop_assert_eq!(expected, BTreeMap::new());
                    prop_assert_eq!(left_out(&menu), rootless.clone());
                    prop_assert_eq!(placed(&menu).len(), rows.len() - rootless.len());
                }
                Err(refusal) => {
                    prop_assert_eq!(&refusal.0, &expected);
                    let message = refusal.to_string();
                    prop_assert_eq!(message.lines().count(), 1 + expected.len());
                }
            }
        }

        /// The import takes the target of an item exactly where a menu item
        /// save takes it, but for a white space around a link that a save
        /// trims, a length, and a `page_id` that the kind does not use, which
        /// the import drops. A `page_link` is refused by the constraint that
        /// the database has for what is wrong with it.
        #[test]
        fn the_import_keeps_the_target_rules_of_a_menu_item_save(
            kind in proptest::sample::select(MenuItemKind::ALL.to_vec()),
            page_id in proptest::option::of(1_i64..12),
            link in proptest::option::of(
                "|/[a-z/]{0,6}|[ /a-z]{1,4}|https?://[a-z]{0,5}(\\.org)?[ /]?|/a{252,258}"
            ),
            name in "[ a-zőű]{0,3}|[a-zőű]{98,103}",
        ) {
            let legacy = LegacyMenuItem {
                name: name.clone(),
                kind: Some(kind.as_str().to_owned()),
                link: link.clone(),
                page_id,
                ..item(3, None, None)
            };
            let used = page_id.filter(|_| kind.links_a_page());
            let saved = MenuItemInput::check(&name, kind, used, link.as_deref());
            // What a save says of the target alone, whatever the name is.
            let saved_target = MenuItemInput::check("Próba", kind, used, link.as_deref());
            let trimmed = link.as_deref().is_none_or(|link| input::trim(link) == link);
            let page_is_there = page_id.is_none_or(|page| page <= 9);
            let menu = menu(std::slice::from_ref(&legacy)).expect("only the row is refused");
            let item = &menu.items()[0];
            prop_assert_eq!(item.drops_page_id, page_id.is_some() && used.is_none());
            match item.import() {
                Ok((imported, exempted)) => {
                    prop_assert_eq!(&imported.name, &name);
                    prop_assert_eq!(imported.page_id, used);
                    prop_assert_eq!(&imported.link, &link);
                    match saved {
                        Ok(saved) => {
                            prop_assert_eq!(item.target.as_ref(), Ok(saved.target()));
                            prop_assert_eq!(exempted, Vec::new());
                        }
                        // Only the lengths are exempted.
                        Err(error) => prop_assert_eq!(
                            Some(error.field()),
                            exempted.first().map(|row| row.field)
                        ),
                    }
                }
                Err(TargetRule::Field(error)) if error.field == NAME_FIELD => {
                    prop_assert_eq!(saved, Err(error.into()));
                }
                Err(TargetRule::Field(error)) => {
                    prop_assert_eq!(saved_target, Err(error.into()));
                }
                Err(TargetRule::LegacyForm { column, form }) => {
                    let (named, refused) = if kind == MenuItemKind::InternalLink {
                        (INTERNAL_LINK_FORM, MenuItemInputError::InternalLinkInvalid)
                    } else {
                        (EXTERNAL_LINK_FORM, MenuItemInputError::ExternalLinkInvalid)
                    };
                    prop_assert_eq!((column, form), (LINK_FIELD, named));
                    // A save looks at the length before the form.
                    let too_long = FieldError::new(
                        LINK_FIELD,
                        FieldRule::TooLong { max: LINK_MAX_CHARS },
                    );
                    prop_assert!(
                        saved_target == Err(refused)
                            || saved_target == Err(too_long.into())
                            || !trimmed,
                        "{:?}", legacy
                    );
                }
                Err(rule) => {
                    prop_assert!(kind.links_a_page(), "{:?}: {}", legacy, rule);
                    let expected = if link.is_some() {
                        check(LINK_CHECK)
                    } else if page_id.is_none() {
                        check(PAGE_CHECK)
                    } else {
                        foreign_key(PAGE_KEY)
                    };
                    prop_assert_eq!(rule, expected);
                    prop_assert!(
                        // A save reads an empty link of a `page_link` as none.
                        saved_target.is_err() || !page_is_there || link.is_some(),
                        "{:?}", legacy
                    );
                }
            }
        }

        /// The cells and the times of any item: the position as given, and
        /// `snapshot_at` where the source has no time.
        #[test]
        fn cells_and_times_hold_the_position_and_the_legacy_instants(
            position in 0_i32..1000,
            created in proptest::option::of(0_i64..4_000_000_000),
            updated in proptest::option::of(0_i64..4_000_000_000),
        ) {
            let at = |seconds: i64| DateTime::from_timestamp(seconds, 0).expect("in range");
            let menu = menu(&[LegacyMenuItem {
                created_at: created.map(at),
                updated_at: updated.map(at),
                ..item(3, None, None)
            }]).expect("a menu");
            let item = &menu.items()[0];
            let (imported, _) = item.import().expect("imported");
            let place = PlacedItem { id: item.id, parent: None, position };
            let cells =
                row_by_column(&DIGESTS, item.expected_cells(&imported, place, snapshot()));
            let cell = |name: &str| {
                cells.iter().find(|(column, _)| *column == name).map(|(_, cell)| cell.clone())
            };
            prop_assert_eq!(
                cell("position"),
                Some(DigestValue::Integer(position.into()).into())
            );
            let times = item.expected_times(snapshot());
            for ((column, stored), time) in TIME_COLUMNS.into_iter().zip([created, updated]).zip(times) {
                let expected = stored.map_or(
                    ExpectedCell::snapshot_at(snapshot()),
                    |seconds| DigestValue::Instant(at(seconds)).into(),
                );
                prop_assert_eq!(cell(column), Some(expected));
                prop_assert_eq!(time, SourceTime::Instant(stored.map_or(snapshot(), at)));
            }
            prop_assert_eq!(
                MenuPart::new(&menu, &BTreeSet::new()).null_instants,
                usize::from(created.is_none()) + usize::from(updated.is_none())
            );
        }
    }
}
