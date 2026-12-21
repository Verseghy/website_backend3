//! The pure rules of the „Információk menü” and its entries, the menu items,
//! „menüpontok” (parity MENU-01, MENU-02; ADR 0011 §4, ADR 0018 §3, ADR
//! 0020, ADR 0021 §6).
//!
//! - The list contract of `GET /api/admin/menu-items` ([`LIST`]): the fields
//!   a list of menu items may be sorted on and the filters it takes.
//! - The properties of a menu item save ([`MenuItemInput::check`], ADR 0018
//!   §3.2): a name of 1 to [`NAME_MAX_CHARS`] characters, trimmed and checked
//!   with the shared input rules of `super::input` (SHR-09, SHR-13), and the
//!   target that the [`MenuItemKind`] asks for: a page for a `page_link`, a
//!   path of the public site for an `internal_link` ([`is_internal_link`]),
//!   an absolute `http` or `https` address for an `external_link`
//!   ([`is_external_link`]), each link at most [`LINK_MAX_CHARS`]
//!   characters. Every limit and CHECK of the `menu_items` table is checked
//!   here, so a value the database would refuse is a field error first,
//!   never a server error.
//! - The rules that need a stored record, applied by the model to what it
//!   read: the linked page must be live, a hidden one included, which the
//!   admin flags ([`check_linked_page`]), and the parent must be live, must
//!   not be the item itself, and must leave the item within
//!   [`MENU_MAX_DEPTH`] levels ([`check_parent`], [`fits_depth`]).
//! - Whether a menu item in the trash may come back where it was
//!   ([`check_restore`], ADR 0011 §3, ADR 0090 "Follow-up work"): its
//!   parent live and not too deep, and its page live ([`MenuRestoreError`]).
//! - Why a move to another parent was refused ([`MenuMoveError`], ADR 0018
//!   §3.2, §3.3): the generic tree rules of `super::tree` decide, with
//!   [`MENU_MAX_DEPTH`] as their cap, and [`MenuMoveError::of_tree`] names
//!   their verdict for the menu; the members of a move's body are
//!   [`MOVE_PARENT_FIELD`] and [`MOVE_INDEX_FIELD`].
//! - What a move's `reorder` entry holds in its `details`
//!   ([`move_entry_details`], ADR 0090 §2): the old and the new parent of a
//!   move to another parent, nothing for a move among the siblings; and the
//!   reading of them that the admin's activity log and history show
//!   ([`moved_parents`], ADR 0098).
//! - The revision snapshot of a menu item ([`MenuItemRevision`], version 1),
//!   which every create and update writes (ADR 0011 §4).
//!
//! The terms are ADR 0021 §6's: the menu is the „Információk menü”, an
//! entry a „menüpont”, and a top-level item with children a „menücsoport”.
//! The tree screen reads the whole menu at once
//! (`GET /api/admin/menu-items/tree`, `models::menu_items::Model::live_tree`,
//! ADR 0018 §3.4). The generic tree functions of ADR 0018 §3.2 live in
//! `super::tree`: the clamped insertion and the dense renumbering of a move,
//! and the depth, height, descendants and cycle check of a move to another
//! parent, which is the only write that changes a parent, and that a
//! restore counts too.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use super::{
    activity::Action,
    input::{self, FieldError, FieldRule},
    list_query::{Direction, FilterKey, ListSpec, SortKey},
    revision::{Reference, RevisionSnapshot},
    tree::{Node, TreeMoveError, check_new_parent},
    v1_params,
};

/// The name field of a menu item save, as the request DTO spells it
/// (`dtos::admin::menu_items::MenuItemCreateRequest`), and its column: the
/// label that the site shows.
pub const NAME_FIELD: &str = "name";

/// The kind field of a menu item save and its column (ADR 0018 §3.1).
pub const KIND_FIELD: &str = "kind";

/// The linked page of a `page_link`, and its column.
pub const PAGE_ID_FIELD: &str = "page_id";

/// The path or address of an `internal_link` or an `external_link`, and its
/// column.
pub const LINK_FIELD: &str = "link";

/// The parent of a new menu item, and its column; none for a top-level item.
pub const PARENT_ID_FIELD: &str = "parent_id";

/// The most characters a menu item's name has, once trimmed: backend1's
/// `varchar(100)` (ADR 0018 §3.1).
pub const NAME_MAX_CHARS: usize = 100;

/// The most characters a menu item's link has, once trimmed (ADR 0018 §3.1).
pub const LINK_MAX_CHARS: usize = 255;

/// The most levels of the „Információk menü”: a menücsoport and its
/// menüpontok. ADR 0018 §3.2 keeps it one constant; both public frontends
/// render exactly two levels (ADR 0018, "Menu").
pub const MENU_MAX_DEPTH: u8 = 2;

/// What a menu item links (ADR 0018 §3.1), the values of the `kind` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MenuItemKind {
    /// A page of the site, by its id (`page_id`): the public site links it at
    /// `/information/<slug>`.
    PageLink,
    /// A path of the public site (`link`), such as `/misc/colleagues`.
    InternalLink,
    /// The address of another site (`link`), such as `https://example.org/`.
    ExternalLink,
}

impl MenuItemKind {
    /// Every kind, in the order the menu form offers them.
    pub const ALL: [Self; 3] = [Self::PageLink, Self::InternalLink, Self::ExternalLink];

    /// The kind as the `kind` column, the revision and the wire spell it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PageLink => "page_link",
            Self::InternalLink => "internal_link",
            Self::ExternalLink => "external_link",
        }
    }

    /// The kind that `text` spells ([`MenuItemKind::as_str`]), exactly.
    ///
    /// - `text`: a stored `kind`.
    ///
    /// `None` for any other text, which the table's CHECK
    /// (`menu_items_kind_known`) keeps out of the column.
    #[must_use]
    pub fn from_stored(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// Whether the kind links a page, so the item stores `page_id` and no
    /// `link`; the two other kinds store a `link` and no `page_id`.
    #[must_use]
    pub const fn links_a_page(self) -> bool {
        matches!(self, Self::PageLink)
    }
}

/// What a checked menu item links: the one target that its kind asks for,
/// so a value with both a page and a link, or with neither, cannot be built
/// (the two shape CHECKs of ADR 0018 §3.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MenuTarget {
    /// A `page_link` to the page with this id.
    Page(i64),
    /// An `internal_link` to this path ([`is_internal_link`]).
    Internal(String),
    /// An `external_link` to this address ([`is_external_link`]).
    External(String),
}

impl MenuTarget {
    /// The kind of the target.
    #[must_use]
    pub const fn kind(&self) -> MenuItemKind {
        match self {
            Self::Page(_) => MenuItemKind::PageLink,
            Self::Internal(_) => MenuItemKind::InternalLink,
            Self::External(_) => MenuItemKind::ExternalLink,
        }
    }

    /// The linked page's id, the `page_id` to store; `None` for a link.
    #[must_use]
    pub const fn page_id(&self) -> Option<i64> {
        match self {
            Self::Page(id) => Some(*id),
            Self::Internal(_) | Self::External(_) => None,
        }
    }

    /// The path or address, the `link` to store; `None` for a page link.
    #[must_use]
    pub fn link(&self) -> Option<&str> {
        match self {
            Self::Page(_) => None,
            Self::Internal(link) | Self::External(link) => Some(link),
        }
    }
}

/// Why a menu item save was refused before the database was asked, by
/// [`MenuItemInput::check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum MenuItemInputError {
    /// A field broke one of the rules that every resource shares: an empty
    /// name or a missing target ([`FieldRule::Required`]), a NUL, or a text
    /// that is too long.
    #[error(transparent)]
    Field(#[from] FieldError),
    /// The save sent a value for the target field that its kind does not
    /// use: a link for a `page_link`, or a page for one of the two link
    /// kinds. The table's shape CHECKs would refuse the row, and quietly
    /// dropping the value would store something else than the editor saw,
    /// so it is refused on that field (`menu.kind_mismatch`).
    #[error("{field} has a value, but the menu item's kind does not use it; send null")]
    KindMismatch {
        /// The field that has the value, [`PAGE_ID_FIELD`] or [`LINK_FIELD`].
        field: &'static str,
    },
    /// The link of an `internal_link` is no path of the public site
    /// ([`is_internal_link`]; `menu.internal_link_invalid`).
    #[error(
        "{LINK_FIELD} of an internal link must start with a single / and hold no white space \
         or control character"
    )]
    InternalLinkInvalid,
    /// The link of an `external_link` is no absolute `http` or `https`
    /// address with a host ([`is_external_link`];
    /// `menu.external_link_invalid`).
    #[error(
        "{LINK_FIELD} of an external link must be an absolute http:// or https:// address with \
         a host and without white space"
    )]
    ExternalLinkInvalid,
}

impl MenuItemInputError {
    /// The field that the refusal names, as the request DTO spells it.
    #[must_use]
    pub const fn field(&self) -> &'static str {
        match self {
            Self::Field(error) => error.field,
            Self::KindMismatch { field } => field,
            Self::InternalLinkInvalid | Self::ExternalLinkInvalid => LINK_FIELD,
        }
    }
}

/// The properties of a menu item save, checked and trimmed: what a create or
/// an update writes from the request, and nothing else (parity SHR-10). The
/// parent of a create is checked against the stored menu ([`check_parent`]);
/// an update never moves an item (ADR 0018 §3.3).
///
/// The only way to build one is [`MenuItemInput::check`], so a value that
/// reaches the model has passed every rule; its fields are private for that
/// reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MenuItemInput {
    /// The trimmed name, 1 to [`NAME_MAX_CHARS`] characters, without U+0000.
    name: String,
    /// What the item links.
    target: MenuTarget,
}

impl MenuItemInput {
    /// Checks the properties of a menu item save, in the order the menu form
    /// shows them, and returns the values to store.
    ///
    /// - `name`: the name as the request sent it.
    /// - `kind`: what the item links.
    /// - `page_id`: the linked page as the request sent it: required for a
    ///   `page_link`, `null` for the other kinds. Whether the page exists and
    ///   is live is the model's to ask ([`check_linked_page`]).
    /// - `link`: the path or address as the request sent it: required for an
    ///   `internal_link` or an `external_link`, `null` (or empty) for a
    ///   `page_link`.
    ///
    /// The name and the link are trimmed; a link is otherwise stored as
    /// typed, never normalised, so the editor sees the address that the site
    /// gets. A link that is empty once trimmed counts as none, as every
    /// optional text does (SHR-09).
    ///
    /// # Errors
    ///
    /// The [`MenuItemInputError`] of the first field that breaks a rule: the
    /// name (`super::input::required_text`, [`NAME_MAX_CHARS`]), then the
    /// target: a missing page or link ([`FieldRule::Required`] on
    /// [`PAGE_ID_FIELD`] or [`LINK_FIELD`]), a value in the field the kind
    /// does not use ([`MenuItemInputError::KindMismatch`]), a link that the
    /// shared rules refuse ([`LINK_MAX_CHARS`]), and a link that is no path
    /// or address of its kind.
    pub fn check(
        name: &str,
        kind: MenuItemKind,
        page_id: Option<i64>,
        link: Option<&str>,
    ) -> Result<Self, MenuItemInputError> {
        let name = input::required_text(NAME_FIELD, name, NAME_MAX_CHARS)?;
        let link = input::optional_text(LINK_FIELD, link, LINK_MAX_CHARS);
        let target = match kind {
            MenuItemKind::PageLink => {
                let page_id =
                    page_id.ok_or_else(|| FieldError::new(PAGE_ID_FIELD, FieldRule::Required))?;
                // An empty link is none; any other text, even one the shared
                // rules would refuse, is a value the kind does not use.
                if !matches!(link, Ok(None)) {
                    return Err(MenuItemInputError::KindMismatch { field: LINK_FIELD });
                }
                MenuTarget::Page(page_id)
            }
            MenuItemKind::InternalLink | MenuItemKind::ExternalLink => {
                let link = link?.ok_or_else(|| FieldError::new(LINK_FIELD, FieldRule::Required))?;
                if page_id.is_some() {
                    return Err(MenuItemInputError::KindMismatch {
                        field: PAGE_ID_FIELD,
                    });
                }
                if kind == MenuItemKind::InternalLink {
                    if !is_internal_link(&link) {
                        return Err(MenuItemInputError::InternalLinkInvalid);
                    }
                    MenuTarget::Internal(link)
                } else {
                    if !is_external_link(&link) {
                        return Err(MenuItemInputError::ExternalLinkInvalid);
                    }
                    MenuTarget::External(link)
                }
            }
        };
        Ok(Self { name, target })
    }

    /// The checked name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the item links.
    #[must_use]
    pub const fn target(&self) -> &MenuTarget {
        &self.target
    }
}

/// Whether `text` is a path of the public site that an `internal_link` may
/// hold (ADR 0018 §3.2): it starts with `/`, its second character is neither
/// `/` nor `\`, and it holds no white space and no control character.
///
/// - `text`: the trimmed link.
///
/// A link that starts with `//` is a protocol-relative address of another
/// host, not a path. A browser reads `/\` the same way: the URL standard
/// (WHATWG) treats `\` like `/` in `http` and `https` addresses, so `/\host`
/// would leave the site as `//host` does; the rule refuses both. White space
/// is any Unicode white space (`char::is_whitespace`), which also covers the
/// characters the admin's `trim` removes (`super::input::is_trimmed`).
#[must_use]
pub fn is_internal_link(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next() == Some('/')
        && !matches!(chars.next(), Some('/' | '\\'))
        && !text.chars().any(is_space_or_control)
}

/// Whether `text` is an address that an `external_link` may hold (ADR 0018
/// §3.2): an absolute `http` or `https` URL with a host.
///
/// - `text`: the trimmed link.
///
/// The text must start with `http://` or `https://` (the scheme in any case)
/// and a host, not a third `/` or a `\`; hold no white space and no control
/// character; and parse as a URL (the `url` crate, which implements the
/// WHATWG URL standard that browsers follow) with a non-empty host. The form
/// is checked on the text itself because the standard's parser forgives
/// forms such as `http:example.org`, `http:\\example.org` or
/// `https:///example.org`, which it reads as `http://example.org/`; the
/// stored text is what the site puts into its links, so only the plain form
/// is taken.
#[must_use]
pub fn is_external_link(text: &str) -> bool {
    let rest = ["http://", "https://"].iter().find_map(|prefix| {
        text.get(..prefix.len())
            .filter(|start| start.eq_ignore_ascii_case(prefix))
            .map(|_| &text[prefix.len()..])
    });
    rest.is_some_and(|rest| !rest.starts_with(['/', '\\']))
        && !text.chars().any(is_space_or_control)
        && Url::parse(text).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some_and(|host| !host.is_empty())
        })
}

/// Whether a link may not hold `c`: any Unicode white space, a character
/// that the admin's `trim` removes (`super::input::is_trimmed`, which adds
/// U+FEFF), or a control character, which a link could only hold by mistake
/// and which a browser would drop or refuse.
fn is_space_or_control(c: char) -> bool {
    c.is_whitespace() || c.is_control() || input::is_trimmed(c)
}

/// What the model read of the page that a `page_link` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LinkedPage {
    /// Whether the page is live, not in the trash.
    pub live: bool,
    /// Whether the page is published; `false` for a hidden one.
    pub published: bool,
}

/// Whether the public site shows a menu item's page: ADR 0018 §3.5 leaves a
/// `page_link` to a hidden page out of the public menu, so the admin flags
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageVisibility {
    /// The page is published; the public menu shows the item.
    Published,
    /// The page is hidden; the save is allowed, but the public menu leaves
    /// the item out until the page is published.
    Hidden,
}

/// Checks the page that a `page_link` save names (ADR 0018 §3.2): it must
/// exist and be live; a hidden page is allowed and flagged.
///
/// - `page`: what the model read of the page, `None` when no page has the
///   id.
///
/// # Errors
///
/// A [`FieldError`] on [`PAGE_ID_FIELD`] with
/// [`FieldRule::UnavailableRecord`] when the page is missing or in the
/// trash.
pub fn check_linked_page(page: Option<LinkedPage>) -> Result<PageVisibility, FieldError> {
    match page {
        Some(LinkedPage {
            live: true,
            published,
        }) => Ok(if published {
            PageVisibility::Published
        } else {
            PageVisibility::Hidden
        }),
        Some(LinkedPage { live: false, .. }) | None => {
            Err(FieldError::new(PAGE_ID_FIELD, FieldRule::UnavailableRecord))
        }
    }
}

/// What the model read of the menu item that a save names as its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParentItem {
    /// The parent's id.
    pub id: i64,
    /// Whether the parent is live, not in the trash.
    pub live: bool,
    /// The parent's depth in the menu: 1 for a top-level item, one more for
    /// each ancestor (ADR 0018 §3.2). The model may stop counting above
    /// [`MENU_MAX_DEPTH`], because any depth from there is refused alike.
    pub depth: u8,
}

/// Why a parent was refused, by [`check_parent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum MenuParentError {
    /// No menu item has the id, or it is in the trash
    /// (`field_unavailable_record`).
    #[error("{PARENT_ID_FIELD} names a menu item that does not exist or is in the trash")]
    Unavailable,
    /// The parent is the item itself (`menu.cycle`). A move also refuses
    /// one of the item's descendants, which needs the tree ([`MenuMoveError`]).
    #[error("{PARENT_ID_FIELD} names the menu item itself")]
    Cycle,
    /// Under the parent, the item would be deeper than [`MENU_MAX_DEPTH`]
    /// levels (`menu.max_depth`).
    #[error("{PARENT_ID_FIELD}: the menu has at most {MENU_MAX_DEPTH} levels")]
    MaxDepth,
}

/// Whether a subtree of `subtree_height` levels fits under a parent at
/// `parent_depth` (ADR 0018 §3.2): `depth(new parent) + height(subtree) ≤`
/// [`MENU_MAX_DEPTH`].
///
/// - `parent_depth`: the new parent's depth, 1 for a top-level item, 0 for
///   no parent (the top level itself).
/// - `subtree_height`: the levels of the item with its descendants, 1 for a
///   single item.
///
/// The sum is taken without overflow, so any depth counts.
#[must_use]
pub const fn fits_depth(parent_depth: u8, subtree_height: u8) -> bool {
    match parent_depth.checked_add(subtree_height) {
        Some(depth) => depth <= MENU_MAX_DEPTH,
        None => false,
    }
}

/// Checks the parent of a single item (ADR 0018 §3.2): the parent exists, is
/// live, is not the item itself, and keeps the item within
/// [`MENU_MAX_DEPTH`] levels.
///
/// - `item`: the item's own id, or `None` for a new item, which no parent
///   can be.
/// - `parent`: what the model read of the parent, `None` when no menu item
///   has the requested id. A top-level item has no parent to check.
///
/// The item is a single one, of height 1: a create adds one without
/// children, and only a move, which checks the whole tree
/// ([`MenuMoveError`]), moves a subtree.
///
/// # Errors
///
/// The [`MenuParentError`] of the first rule broken, in the order above.
pub fn check_parent(item: Option<i64>, parent: Option<ParentItem>) -> Result<(), MenuParentError> {
    let parent = match parent {
        Some(parent) if parent.live => parent,
        Some(_) | None => return Err(MenuParentError::Unavailable),
    };
    if item == Some(parent.id) {
        return Err(MenuParentError::Cycle);
    }
    if !fits_depth(parent.depth, 1) {
        return Err(MenuParentError::MaxDepth);
    }
    Ok(())
}

/// Why a menu item in the trash cannot come back (ADR 0011 §3, ADR 0018
/// §3.3, ADR 0090 "Follow-up work"), by [`check_restore`]: a restore names no
/// field, so each refusal is a `409` of its own whose message names the row
/// in the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MenuRestoreError {
    /// The item's parent is in the trash too (`menu.restore_parent_trashed`):
    /// the item would be live under a trashed item, which the public menu
    /// never shows and no other write allows.
    #[error("the menu item's parent is in the trash")]
    ParentTrashed,
    /// Under its parent, the item would be deeper than [`MENU_MAX_DEPTH`]
    /// levels (`menu.restore_max_depth`): the parent moved under another item
    /// while the item was in the trash, since a move counts only the live
    /// items under the one it moves.
    #[error("under its parent, the menu item would be deeper than {MENU_MAX_DEPTH} levels")]
    MaxDepth,
    /// The page that the item links is in the trash
    /// (`menu.restore_page_trashed`): a live item may link only a live page
    /// (ADR 0018 §3.2), which also keeps the page's own delete rule true
    /// (§2.5).
    #[error("the page that the menu item links is in the trash")]
    PageTrashed,
    /// The stored menu cannot be read as a tree: the parent's ancestors do
    /// not lead to the top level, or the rows hang on a cycle. A defect that
    /// the menu's writes keep out, and no fault of the request.
    #[error("the stored menu cannot take the item back: {0}")]
    Defect(TreeMoveError),
}

/// Checks that a menu item in the trash may come back where it was (ADR 0011
/// §3, ADR 0018 §3.2, §3.3), in this order: its parent, if it has one, is
/// live; under it the item, with every live item under the item, stays
/// within [`MENU_MAX_DEPTH`] levels; and the page that it links, if it links
/// one, is live. A hidden page is allowed, as for a save.
///
/// - `menu`: the live menu items, as the model read them under the menu's
///   table lock; the trashed item is not among them (a node with its id is
///   left out).
/// - `item`: the trashed item's place as stored: its id and the parent that
///   it kept. Its position does not count: a restore puts it last.
/// - `page`: what the model read of the page that the item links, `None`
///   when it links none.
///
/// The parent's depth and the item's height are counted with the generic
/// tree rules (`super::tree::check_new_parent`), as for a move. A trashed
/// item has no live items under it while the menu's writes hold their rules
/// (a delete is refused while it has live children, and a create, a move or
/// a restore never puts one under an item in the trash), so it comes back
/// alone, but the count holds either way.
///
/// # Errors
///
/// The [`MenuRestoreError`] of the first rule broken, in the order above, or
/// [`MenuRestoreError::Defect`] when the stored menu is no tree.
pub fn check_restore(
    menu: &[Node<i64>],
    item: Node<i64>,
    page: Option<LinkedPage>,
) -> Result<(), MenuRestoreError> {
    let nodes: Vec<Node<i64>> = menu
        .iter()
        .filter(|node| node.id != item.id)
        .copied()
        .chain([item])
        .collect();
    match check_new_parent(&nodes, item.id, item.parent, Some(MENU_MAX_DEPTH)) {
        Ok(()) => {}
        Err(TreeMoveError::UnknownParent) => return Err(MenuRestoreError::ParentTrashed),
        Err(TreeMoveError::MaxDepth) => return Err(MenuRestoreError::MaxDepth),
        Err(defect) => return Err(MenuRestoreError::Defect(defect)),
    }
    match page {
        Some(LinkedPage { live: false, .. }) => Err(MenuRestoreError::PageTrashed),
        Some(LinkedPage { live: true, .. }) | None => Ok(()),
    }
}

/// The parent member of a move's body, `POST /api/admin/menu-items/{id}/move`,
/// spelt as ADR 0018 §3.3 spells it (`dtos::admin::menu_items::MenuItemMoveRequest`):
/// the `field` of a refused parent.
pub const MOVE_PARENT_FIELD: &str = "parentId";

/// The index member of a move's body: where the item goes among its
/// siblings, from 0, clamped to the list (ADR 0018 §3.3,
/// `crate::domain::tree::insertion_index`).
pub const MOVE_INDEX_FIELD: &str = "index";

/// Why a move of a menu item to another parent was refused (ADR 0018 §3.2,
/// §3.3): always for the parent that the move names, so on the move's
/// [`MOVE_PARENT_FIELD`]. The model reads the rules' verdict from the whole
/// tree (`crate::domain::tree::plan_tree_move`, with [`MENU_MAX_DEPTH`] as
/// the cap) and turns it into this with [`MenuMoveError::of_tree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum MenuMoveError {
    /// No live menu item has the id: none has it, or it is in the trash
    /// (`field_unavailable_record`).
    #[error("{MOVE_PARENT_FIELD} names a menu item that does not exist or is in the trash")]
    UnavailableParent,
    /// The new parent is the item itself or one of the items under it, so
    /// the item would hang under itself (`menu.cycle`).
    #[error("{MOVE_PARENT_FIELD} names the menu item itself or one of the items under it")]
    Cycle,
    /// Under the new parent, the item or one of the items under it would be
    /// deeper than [`MENU_MAX_DEPTH`] levels (`menu.max_depth`).
    #[error("{MOVE_PARENT_FIELD}: the menu has at most {MENU_MAX_DEPTH} levels")]
    MaxDepth,
}

impl MenuMoveError {
    /// The menu's refusal for a tree's refusal of a move, `None` for the
    /// tree's errors that refuse no parent.
    ///
    /// - `error`: what `crate::domain::tree::plan_tree_move` refused the
    ///   move for.
    ///
    /// `None` for an item that is not in the tree, which the model answers
    /// as a missing item, and for stored rows that no move can renumber or
    /// whose ancestors do not lead to the top level, which are defects in the
    /// stored data and no fault of the request.
    #[must_use]
    pub const fn of_tree(error: &TreeMoveError) -> Option<Self> {
        match error {
            TreeMoveError::UnknownParent => Some(Self::UnavailableParent),
            TreeMoveError::Cycle => Some(Self::Cycle),
            TreeMoveError::MaxDepth => Some(Self::MaxDepth),
            TreeMoveError::NotFound
            | TreeMoveError::BrokenAncestry
            | TreeMoveError::Positions(_) => None,
        }
    }
}

/// The member of a move's `reorder` entry `details` that names the parent
/// that a move to another parent took the item from: its id, or `null` for
/// the top level (ADR 0090 §2; research: DECISIONS R61 (D277)).
pub const MOVE_OLD_PARENT_KEY: &str = "old_parent_id";

/// The member of a move's `reorder` entry `details` that names the parent
/// that a move to another parent took the item to: its id, or `null` for the
/// top level.
pub const MOVE_NEW_PARENT_KEY: &str = "new_parent_id";

/// The `details` of the `reorder` entry of a menu item's move: for a move to
/// another parent, `{"old_parent_id": <id or null>, "new_parent_id": <id or
/// null>}`, where `null` is the top level (ADR 0090 §2); `None` for a move
/// among the siblings, whose entry holds no details (ADR 0080 §2).
///
/// - `old_parent`: the item's parent as the move read it under its lock,
///   `None` for the top level. It is where the item was, which may differ
///   from the parent that the editor's screen showed (ADR 0090, Q3).
/// - `new_parent`: the item's parent after the move, `None` for the top
///   level.
///
/// Ids, not names, as the other details of the log hold (a copy's source
/// page, `super::pages::clone_entry_details`): the entry's label already
/// names the item, and an id stays a fact of the log when the parent is
/// renamed or purged later (ADR 0011 §5).
#[must_use]
pub fn move_entry_details(
    old_parent: Option<i64>,
    new_parent: Option<i64>,
) -> Option<Map<String, Value>> {
    (old_parent != new_parent).then(|| {
        Map::from_iter([
            (MOVE_OLD_PARENT_KEY.to_owned(), Value::from(old_parent)),
            (MOVE_NEW_PARENT_KEY.to_owned(), Value::from(new_parent)),
        ])
    })
}

/// The two parents that the `reorder` entry of a menu item's move to another
/// parent names, read back from its `details` ([`moved_parents`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovedParents {
    /// The parent that the item left; `None` for the top level.
    pub old_parent: Option<i64>,
    /// The parent that the item joined; `None` for the top level.
    pub new_parent: Option<i64>,
}

impl MovedParents {
    /// The ids of the parents that are menu items, the old one first: none,
    /// one or two, since the top level is no item.
    pub fn ids(self) -> impl Iterator<Item = i64> {
        self.old_parent.into_iter().chain(self.new_parent)
    }
}

/// The parents that an activity entry names, if it is the `reorder` entry of
/// a menu item's move to another parent: the reading of what
/// [`move_entry_details`] stored, which the admin's „Tevékenységnapló” and
/// „Előzmények” show (ADR 0098; research: DECISIONS R63 (D285)).
///
/// - `entity_type`: the table of the entry's record, `None` for an entry
///   without one, such as a media entry's.
/// - `action`: the entry's action.
/// - `details`: its stored `details`.
///
/// `None` for every other entry, a move among the siblings included, which
/// stores no details (ADR 0080 §2), and for details that [`move_entry_details`]
/// never writes: a member missing, a member that is neither `null` nor an id
/// from 1 to [`v1_params::MAX_ID`], or two equal parents. Those were not
/// written by a move, and the wire type shows nothing of them; so the wire
/// never carries a parent that the admin's reader refuses, which would fail
/// the whole page (`parseParentChange`, `isRecordId`). Nothing else of
/// `details` is read, so the allow-list of the history's wire types (ADR
/// 0005) gains these two members and no other.
#[must_use]
pub fn moved_parents(
    entity_type: Option<&str>,
    action: Action,
    details: Option<&Value>,
) -> Option<MovedParents> {
    if entity_type != Some(MenuItemRevision::ENTITY_TYPE) || action != Action::Reorder {
        return None;
    }
    let details = details?.as_object()?;
    // `Some(None)` for the top level, `None` for a member that is missing or
    // is neither null nor an id that a menu item can have: a bigserial id is
    // at least 1, and every JSON client reads it exactly only up to 2^53 − 1
    // (ADR 0005 §3).
    let parent = |key: &str| match details.get(key)? {
        Value::Null => Some(None),
        value => value
            .as_i64()
            .filter(|id| (1..=v1_params::MAX_ID).contains(id))
            .map(Some),
    };
    let moved = MovedParents {
        old_parent: parent(MOVE_OLD_PARENT_KEY)?,
        new_parent: parent(MOVE_NEW_PARENT_KEY)?,
    };
    // A move to another parent changes the parent: `move_entry_details`
    // writes nothing for two equal ones, so they would read as „X → X”.
    (moved.old_parent != moved.new_parent).then_some(moved)
}

/// The revision snapshot of a menu item (ADR 0011 §4), version 1: what a
/// save writes, as stored after it, in the order of the menu form.
///
/// The place in the menu, `parent_id` and `position`, is not in it: an
/// update never moves an item (ADR 0018 §3.3), so a revert gives the form
/// its name and its target back and leaves the item where it is. The moves
/// write their own `reorder` entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItemRevision {
    /// The item's name.
    pub name: String,
    /// The item's kind, as [`MenuItemKind::as_str`] spells it.
    pub kind: String,
    /// The linked page of a `page_link`, `None` for the other kinds.
    pub page_id: Option<i64>,
    /// The path or address of a link, `None` for a `page_link`.
    pub link: Option<String>,
}

impl RevisionSnapshot for MenuItemRevision {
    const ENTITY_TYPE: &'static str = "menu_items";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &[NAME_FIELD, KIND_FIELD, PAGE_ID_FIELD, LINK_FIELD];
    const REFERENCES: &'static [Reference] = &[Reference {
        field: PAGE_ID_FIELD,
        table: "pages",
    }];
}

/// What the admin list of menu items accepts (the shared list contract of
/// `super::list_query`), which the paged list route
/// `GET /api/admin/menu-items` serves: to the `getList` and `getMany` of
/// the admin's data provider, and to scripts. No admin screen pages through
/// it: the tree screen and the create form's parent picker
/// (`TreeParentInput`, ADR 0018 §3.4 "Parent picker") read the whole menu
/// through the tree route instead.
///
/// - Sort fields: the name, the kind, the menücsoport's name, the position
///   among the siblings, the last change, and `id`; the texts in the
///   Hungarian alphabet (ADR 0020 §4).
/// - Default order: the newest item first, by id, as backend1 listed them
///   (SHR-03; research: SYNTHESIS §3.6.1).
/// - Filters: `id`, for ra-core's `getMany`; the search box, `q`, over the
///   name, the link, the linked page's title and the menücsoport's name,
///   the texts that the list shows (ADR 0020 §3, SHR-04); `parent_id`, the
///   items of one menücsoport, which sorted by `position` are its order on
///   the site; `top_level`, the items without a parent, the menücsoportok
///   that an item may go under, which stays for API and script clients;
///   and `trashed`, the items in the trash instead of the live ones (ADR
///   0011 §8), with the same sorts and filters.
///
/// The field names are those of the menu item DTO
/// (`dtos::admin::menu_items::MenuItemResponse`), because ra-core sorts on a
/// record's fields. The joined columns need the joins of
/// `models::menu_items`: `pages` for the linked page and `parents`, the
/// table again, for the parent.
pub const LIST: ListSpec = ListSpec {
    sort_keys: &[
        SortKey::text("name", "name"),
        SortKey::plain("kind", "kind"),
        SortKey::text("parent_name", "parents.name"),
        SortKey::plain("position", "position"),
        SortKey::plain("updated_at", "updated_at"),
        SortKey::plain("id", "id"),
    ],
    default_sort: "id",
    default_direction: Direction::Desc,
    filters: &[
        FilterKey::ids("id", "id"),
        FilterKey::search(&["name", "link", "pages.title", "parents.name"]),
        FilterKey::ids("parent_id", "parent_id"),
        FilterKey::is_null("top_level", "parent_id"),
        FilterKey::trash(),
    ],
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::{
        activity::CHANGED_FIELDS_KEY,
        input::{NUL, char_count, trim},
        list_query::{Collation, FilterValue, ListQueryError, OrderTerm, parse},
        revision::{REVERT_OF_KEY, check_snapshot_type, read_snapshot, snapshot_object},
        tree::MoveError,
    };

    /// The refusal of `rule` on `field`.
    fn refused(field: &'static str, rule: FieldRule) -> MenuItemInputError {
        MenuItemInputError::Field(FieldError::new(field, rule))
    }

    /// `MenuItemInput::check` of an item named „Rólunk” of `kind` with
    /// `page_id` and `link`.
    fn target(
        kind: MenuItemKind,
        page_id: Option<i64>,
        link: Option<&str>,
    ) -> Result<MenuItemInput, MenuItemInputError> {
        MenuItemInput::check("Rólunk", kind, page_id, link)
    }

    #[test]
    fn the_kinds_are_spelt_as_the_column_and_read_back_exactly() {
        assert_eq!(
            MenuItemKind::ALL.map(MenuItemKind::as_str),
            ["page_link", "internal_link", "external_link"]
        );
        for kind in MenuItemKind::ALL {
            assert_eq!(MenuItemKind::from_stored(kind.as_str()), Some(kind));
        }
        for text in ["", "Page_link", "page_link ", "page-link", "link"] {
            assert_eq!(MenuItemKind::from_stored(text), None, "{text:?}");
        }
        assert!(MenuItemKind::PageLink.links_a_page());
        assert!(!MenuItemKind::InternalLink.links_a_page());
        assert!(!MenuItemKind::ExternalLink.links_a_page());
    }

    #[test]
    fn a_page_link_stores_its_page_and_no_link() {
        let input = MenuItemInput::check("  Rólunk ", MenuItemKind::PageLink, Some(7), None)
            .expect("valid");
        assert_eq!(input.name(), "Rólunk");
        assert_eq!(input.target(), &MenuTarget::Page(7));
        assert_eq!(input.target().kind(), MenuItemKind::PageLink);
        assert_eq!(
            (input.target().page_id(), input.target().link()),
            (Some(7), None)
        );
        // An empty link is none (SHR-09).
        for empty in ["", "  ", "\t"] {
            assert_eq!(
                target(MenuItemKind::PageLink, Some(7), Some(empty)),
                Ok(input.clone()),
                "{empty:?}"
            );
        }
    }

    #[test]
    fn an_internal_and_an_external_link_store_their_link_trimmed_and_no_page() {
        let internal = target(MenuItemKind::InternalLink, None, Some(" /hirek?oldal=2 "))
            .expect("an internal link");
        assert_eq!(
            internal.target(),
            &MenuTarget::Internal("/hirek?oldal=2".to_owned())
        );
        assert_eq!(
            (internal.target().page_id(), internal.target().link()),
            (None, Some("/hirek?oldal=2"))
        );
        let external = target(
            MenuItemKind::ExternalLink,
            None,
            Some("HTTPS://Example.org/Ünnep#x"),
        )
        .expect("an external link");
        // Stored as typed: never normalised to the parser's form.
        assert_eq!(
            external.target(),
            &MenuTarget::External("HTTPS://Example.org/Ünnep#x".to_owned())
        );
        assert_eq!(external.target().kind(), MenuItemKind::ExternalLink);
    }

    #[test]
    fn each_kind_requires_its_own_target() {
        assert_eq!(
            target(MenuItemKind::PageLink, None, None),
            Err(refused(PAGE_ID_FIELD, FieldRule::Required))
        );
        for kind in [MenuItemKind::InternalLink, MenuItemKind::ExternalLink] {
            for link in [None, Some(""), Some(" \n ")] {
                assert_eq!(
                    target(kind, None, link),
                    Err(refused(LINK_FIELD, FieldRule::Required)),
                    "{kind:?} {link:?}"
                );
            }
        }
    }

    #[test]
    fn a_value_in_the_field_that_the_kind_does_not_use_is_refused() {
        // backend1's form sent the first page's id with every internal link
        // (ADR 0018, "Menu"); such a value is refused, never dropped.
        for link in ["/hirek", "x", "\0"] {
            assert_eq!(
                target(MenuItemKind::PageLink, Some(1), Some(link)),
                Err(MenuItemInputError::KindMismatch { field: LINK_FIELD }),
                "{link:?}"
            );
        }
        for (kind, link) in [
            (MenuItemKind::InternalLink, "/hirek"),
            (MenuItemKind::ExternalLink, "https://example.org"),
        ] {
            assert_eq!(
                target(kind, Some(1), Some(link)),
                Err(MenuItemInputError::KindMismatch {
                    field: PAGE_ID_FIELD
                }),
                "{kind:?}"
            );
        }
        // The missing target comes first: the form names the empty input.
        assert_eq!(
            target(MenuItemKind::InternalLink, Some(1), None),
            Err(refused(LINK_FIELD, FieldRule::Required))
        );
    }

    #[test]
    fn a_name_has_one_to_a_hundred_characters_once_trimmed() {
        for (name, expected) in [
            ("", Err(refused(NAME_FIELD, FieldRule::Required))),
            (
                " \u{a0}\u{feff} ",
                Err(refused(NAME_FIELD, FieldRule::Required)),
            ),
            ("R", Ok("R".to_owned())),
            (&"ő".repeat(NAME_MAX_CHARS), Ok("ő".repeat(NAME_MAX_CHARS))),
            (
                &"ő".repeat(NAME_MAX_CHARS + 1),
                Err(refused(
                    NAME_FIELD,
                    FieldRule::TooLong {
                        max: NAME_MAX_CHARS,
                    },
                )),
            ),
            (
                "Ró\0lunk",
                Err(refused(NAME_FIELD, FieldRule::InvalidCharacter)),
            ),
        ] {
            assert_eq!(
                MenuItemInput::check(name, MenuItemKind::PageLink, Some(1), None)
                    .map(|input| input.name().to_owned()),
                expected,
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_link_has_at_most_255_characters_and_no_nul() {
        let longest = format!("/{}", "a".repeat(LINK_MAX_CHARS - 1));
        assert!(target(MenuItemKind::InternalLink, None, Some(&longest)).is_ok());
        assert_eq!(
            target(
                MenuItemKind::InternalLink,
                None,
                Some(&format!("{longest}a"))
            ),
            Err(refused(
                LINK_FIELD,
                FieldRule::TooLong {
                    max: LINK_MAX_CHARS
                }
            ))
        );
        // Counted in characters, as every limit is.
        let accented = format!("https://ö.hu/{}", "é".repeat(LINK_MAX_CHARS - 13));
        assert_eq!(char_count(&accented), LINK_MAX_CHARS);
        assert!(target(MenuItemKind::ExternalLink, None, Some(&accented)).is_ok());
        assert_eq!(
            target(MenuItemKind::ExternalLink, None, Some("https://a.hu/\0")),
            Err(refused(LINK_FIELD, FieldRule::InvalidCharacter))
        );
    }

    #[test]
    fn an_internal_link_is_a_path_of_the_site() {
        // The paths of the three internal links of today's menu (items 9, 10
        // and 14; data-migration.md §6.11) pass, so the import keeps them as
        // they are.
        for link in [
            "/archive",
            "/misc/authors",
            "/misc/colleagues",
            "/",
            "/hirek",
            "/information/rolunk",
            "/hirek?oldal=2#lista",
            "/a/b//c",
            "/ünnep",
            "/a\\b",
        ] {
            assert!(is_internal_link(link), "{link:?}");
            assert!(target(MenuItemKind::InternalLink, None, Some(link)).is_ok());
        }
        for link in [
            "hirek",
            "//example.org",
            "/\\example.org",
            "https://example.org",
            "/hi rek",
            "/hi\trek",
            "/hi\u{a0}rek",
            "/hi\u{2028}rek",
            "/hi\u{feff}rek",
            "/hi\u{7f}rek",
            "\\hirek",
            "./hirek",
            "?x",
        ] {
            assert!(!is_internal_link(link), "{link:?}");
            assert_eq!(
                target(MenuItemKind::InternalLink, None, Some(link)),
                Err(MenuItemInputError::InternalLinkInvalid),
                "{link:?}"
            );
        }
    }

    #[test]
    fn an_external_link_is_an_absolute_http_or_https_address_with_a_host() {
        for link in [
            "http://example.org",
            "https://example.org/",
            "https://www.example.org/a/b?c=d#e",
            "HTTP://EXAMPLE.ORG",
            "https://ünnep.example/",
            "https://example.org:8443/x",
            "https://192.0.2.1/",
            "https://[2001:db8::1]/",
        ] {
            assert!(is_external_link(link), "{link:?}");
            assert!(target(MenuItemKind::ExternalLink, None, Some(link)).is_ok());
        }
        for link in [
            "example.org",
            "www.example.org",
            "/hirek",
            "//example.org",
            "ftp://example.org",
            "mailto:info@example.org",
            "javascript:alert(1)",
            "data:text/html,x",
            "http://",
            "https://",
            "http:example.org",
            "http:/example.org",
            "http:\\\\example.org",
            "https:///example.org",
            "http://\\\\example.org",
            "https://exa mple.org",
            "https://example.org/a b",
            // Inside the address: at its end, trimming would remove the
            // no-break space before the check.
            "https://example.org/a\u{a0}b",
            // U+FEFF is neither white space nor a control character to
            // Rust, and the URL parser percent-encodes it: only the admin's
            // trim set (`input::is_trimmed`) refuses it.
            "https://example.org/a\u{feff}b",
            "https://example.org/\u{7f}",
            "https://exa%mple.org",
            "https://[::1",
            "httpx://example.org",
        ] {
            assert!(!is_external_link(link), "{link:?}");
            assert_eq!(
                target(MenuItemKind::ExternalLink, None, Some(link)),
                Err(MenuItemInputError::ExternalLinkInvalid),
                "{link:?}"
            );
        }
    }

    #[test]
    fn a_link_of_one_kind_is_refused_as_the_other() {
        assert_eq!(
            target(
                MenuItemKind::InternalLink,
                None,
                Some("https://example.org")
            ),
            Err(MenuItemInputError::InternalLinkInvalid)
        );
        assert_eq!(
            target(MenuItemKind::ExternalLink, None, Some("/hirek")),
            Err(MenuItemInputError::ExternalLinkInvalid)
        );
    }

    #[test]
    fn the_name_is_checked_before_the_target() {
        assert_eq!(
            MenuItemInput::check("", MenuItemKind::InternalLink, Some(1), Some("x")),
            Err(refused(NAME_FIELD, FieldRule::Required))
        );
    }

    #[test]
    fn every_refusal_names_its_field_and_describes_the_rule() {
        for (error, field) in [
            (refused(NAME_FIELD, FieldRule::Required), NAME_FIELD),
            (
                MenuItemInputError::KindMismatch {
                    field: PAGE_ID_FIELD,
                },
                PAGE_ID_FIELD,
            ),
            (MenuItemInputError::InternalLinkInvalid, LINK_FIELD),
            (MenuItemInputError::ExternalLinkInvalid, LINK_FIELD),
        ] {
            assert_eq!(error.field(), field);
            assert!(error.to_string().starts_with(field), "{error}");
        }
    }

    #[test]
    fn a_linked_page_must_be_live_and_a_hidden_one_is_flagged() {
        let page = |live, published| Some(LinkedPage { live, published });
        assert_eq!(
            check_linked_page(page(true, true)),
            Ok(PageVisibility::Published)
        );
        assert_eq!(
            check_linked_page(page(true, false)),
            Ok(PageVisibility::Hidden)
        );
        for missing in [None, page(false, true), page(false, false)] {
            assert_eq!(
                check_linked_page(missing),
                Err(FieldError::new(PAGE_ID_FIELD, FieldRule::UnavailableRecord)),
                "{missing:?}"
            );
        }
    }

    #[test]
    fn a_tree_refusal_names_the_parent_and_a_defect_names_nothing() {
        assert_eq!(
            MenuMoveError::of_tree(&TreeMoveError::UnknownParent),
            Some(MenuMoveError::UnavailableParent)
        );
        assert_eq!(
            MenuMoveError::of_tree(&TreeMoveError::Cycle),
            Some(MenuMoveError::Cycle)
        );
        assert_eq!(
            MenuMoveError::of_tree(&TreeMoveError::MaxDepth),
            Some(MenuMoveError::MaxDepth)
        );
        assert_eq!(MenuMoveError::of_tree(&TreeMoveError::NotFound), None);
        assert_eq!(MenuMoveError::of_tree(&TreeMoveError::BrokenAncestry), None);
        // The refusals name the member that the body spells (ADR 0018 §3.3).
        assert_eq!(MOVE_PARENT_FIELD, "parentId");
        assert_eq!(MOVE_INDEX_FIELD, "index");
        for refusal in [
            MenuMoveError::UnavailableParent,
            MenuMoveError::Cycle,
            MenuMoveError::MaxDepth,
        ] {
            assert!(
                refusal.to_string().starts_with(MOVE_PARENT_FIELD),
                "{refusal:?}"
            );
        }
        assert_eq!(
            MenuMoveError::MaxDepth.to_string(),
            "parentId: the menu has at most 2 levels"
        );
    }

    #[test]
    fn a_move_to_another_parent_names_both_parents_and_null_is_the_top_level() {
        // Into a menücsoport from the top level, out of one to the top
        // level, and from one menücsoport to another (ADR 0090 §2).
        assert_eq!(
            move_entry_details(None, Some(4)).map(Value::Object),
            Some(json!({"old_parent_id": null, "new_parent_id": 4}))
        );
        assert_eq!(
            move_entry_details(Some(4), None).map(Value::Object),
            Some(json!({"old_parent_id": 4, "new_parent_id": null}))
        );
        assert_eq!(
            move_entry_details(Some(4), Some(7)).map(Value::Object),
            Some(json!({"old_parent_id": 4, "new_parent_id": 7}))
        );
        // A move among the siblings, of the top level or of a menücsoport,
        // keeps its entry without details (ADR 0080 §2).
        assert_eq!(move_entry_details(None, None), None);
        assert_eq!(move_entry_details(Some(4), Some(4)), None);
        // Neither key is one of a save's own details, the changed fields
        // that a record's history reads (`crate::domain::history::
        // changed_fields`) or a revert's source, so the „Előzmények” panel
        // shows a move as no change of a field.
        for key in [MOVE_OLD_PARENT_KEY, MOVE_NEW_PARENT_KEY] {
            assert!(![CHANGED_FIELDS_KEY, REVERT_OF_KEY].contains(&key), "{key}");
        }
    }

    #[test]
    fn the_parents_of_a_move_are_read_back_from_its_entry_only() {
        let menu = Some("menu_items");
        let stored = |old, new| {
            move_entry_details(old, new)
                .map(Value::Object)
                .expect("a change")
        };
        // Into a menücsoport, out of one, and from one to another (ADR 0090
        // §2), each as stored.
        for (old_parent, new_parent) in [(None, Some(4)), (Some(4), None), (Some(4), Some(7))] {
            let details = stored(old_parent, new_parent);
            assert_eq!(
                moved_parents(menu, Action::Reorder, Some(&details)),
                Some(MovedParents {
                    old_parent,
                    new_parent
                }),
                "{details}"
            );
        }
        let details = stored(Some(4), None);
        // A move among the siblings stores no details (ADR 0080 §2).
        assert_eq!(moved_parents(menu, Action::Reorder, None), None);
        // Another action, another table or none: the same members name no
        // parent there (ADR 0005, the history's allow-list).
        for action in Action::ALL
            .iter()
            .filter(|action| **action != Action::Reorder)
        {
            assert_eq!(
                moved_parents(menu, *action, Some(&details)),
                None,
                "{action:?}"
            );
        }
        for entity_type in [None, Some("banners"), Some("pages"), Some("MENU_ITEMS")] {
            assert_eq!(
                moved_parents(entity_type, Action::Reorder, Some(&details)),
                None,
                "{entity_type:?}"
            );
        }
        // The ids at the ends of the range that the admin reads (ADR 0005
        // §3).
        let ends = stored(Some(1), Some(v1_params::MAX_ID));
        assert_eq!(
            moved_parents(menu, Action::Reorder, Some(&ends)),
            Some(MovedParents {
                old_parent: Some(1),
                new_parent: Some(v1_params::MAX_ID)
            })
        );
        // Details that no move wrote: a member missing, neither an id nor
        // null, an id that no menu item has or that the admin cannot read
        // exactly, or two equal parents, which `move_entry_details` never
        // stores.
        for details in [
            json!({}),
            json!([4, null]),
            json!({"old_parent_id": 4}),
            json!({"new_parent_id": null}),
            json!({"old_parent_id": "4", "new_parent_id": null}),
            json!({"old_parent_id": 4.5, "new_parent_id": null}),
            json!({"old_parent_id": 4, "new_parent_id": false}),
            json!({"old_parent_id": u64::MAX, "new_parent_id": 7}),
            json!({"old_parent_id": 0, "new_parent_id": null}),
            json!({"old_parent_id": null, "new_parent_id": -4}),
            json!({"old_parent_id": i64::MIN, "new_parent_id": 7}),
            json!({"old_parent_id": v1_params::MAX_ID + 1, "new_parent_id": 7}),
            json!({"old_parent_id": 4, "new_parent_id": i64::MAX}),
            json!({"old_parent_id": null, "new_parent_id": null}),
            json!({"old_parent_id": 4, "new_parent_id": 4}),
            json!({"changed_fields": ["name"]}),
        ] {
            assert_eq!(
                moved_parents(menu, Action::Reorder, Some(&details)),
                None,
                "{details}"
            );
        }
        // Only the two members are read.
        assert_eq!(
            moved_parents(
                menu,
                Action::Reorder,
                Some(&json!({"old_parent_id": 4, "new_parent_id": null, "note": "x"}))
            ),
            Some(MovedParents {
                old_parent: Some(4),
                new_parent: None
            })
        );
    }

    #[test]
    fn a_moves_parent_ids_leave_out_the_top_level() {
        let ids = |old_parent, new_parent| {
            MovedParents {
                old_parent,
                new_parent,
            }
            .ids()
            .collect::<Vec<_>>()
        };
        assert_eq!(ids(None, Some(4)), [4]);
        assert_eq!(ids(Some(4), None), [4]);
        assert_eq!(ids(Some(4), Some(7)), [4, 7]);
        assert_eq!(ids(None, None), Vec::<i64>::new());
    }

    #[test]
    fn the_depth_rule_is_adr_0018s_sum() {
        assert_eq!(MENU_MAX_DEPTH, 2);
        // No parent (0) and a top-level parent (1) take a single item.
        assert!(fits_depth(0, 1));
        assert!(fits_depth(1, 1));
        // A menücsoport with children fits only at the top level.
        assert!(fits_depth(0, 2));
        assert!(!fits_depth(1, 2));
        // A child cannot have children.
        assert!(!fits_depth(2, 1));
        assert!(!fits_depth(u8::MAX, 1));
        assert!(!fits_depth(1, u8::MAX));
    }

    #[test]
    fn a_parent_is_live_not_the_item_and_at_the_top_level() {
        let parent = |id, live, depth| Some(ParentItem { id, live, depth });
        assert_eq!(check_parent(None, parent(3, true, 1)), Ok(()));
        assert_eq!(check_parent(Some(4), parent(3, true, 1)), Ok(()));
        assert_eq!(check_parent(None, None), Err(MenuParentError::Unavailable));
        assert_eq!(
            check_parent(None, parent(3, false, 1)),
            Err(MenuParentError::Unavailable)
        );
        assert_eq!(
            check_parent(Some(3), parent(3, true, 1)),
            Err(MenuParentError::Cycle)
        );
        for depth in [2, 3, u8::MAX] {
            assert_eq!(
                check_parent(None, parent(3, true, depth)),
                Err(MenuParentError::MaxDepth),
                "{depth}"
            );
        }
        // The rules come in order: a trashed parent is unavailable first.
        assert_eq!(
            check_parent(Some(3), parent(3, false, 2)),
            Err(MenuParentError::Unavailable)
        );
        assert!(
            MenuParentError::MaxDepth
                .to_string()
                .starts_with(PARENT_ID_FIELD)
        );
    }

    /// A revision with a page.
    fn revision() -> MenuItemRevision {
        MenuItemRevision {
            name: "Rólunk".to_owned(),
            kind: "page_link".to_owned(),
            page_id: Some(7),
            link: None,
        }
    }

    #[test]
    fn the_revision_snapshot_is_version_one_of_the_form_without_the_place() {
        check_snapshot_type::<MenuItemRevision>().expect("a valid snapshot type");
        assert_eq!(MenuItemRevision::ENTITY_TYPE, "menu_items");
        assert_eq!(MenuItemRevision::SCHEMA_VERSION, 1);
        assert_eq!(
            Value::Object(snapshot_object(&revision()).expect("the allow-list")),
            json!({"name": "Rólunk", "kind": "page_link", "page_id": 7, "link": null})
        );
        assert_eq!(
            MenuItemRevision::REFERENCES,
            [Reference {
                field: PAGE_ID_FIELD,
                table: "pages"
            }]
        );
    }

    #[test]
    fn the_menu_item_list_meets_the_list_contract() {
        assert_eq!(LIST.problems(), Vec::<String>::new());
    }

    #[test]
    fn menu_items_are_listed_by_id_the_newest_first() {
        let query = parse(&LIST, None).expect("the default");
        assert_eq!(
            query.order(),
            [OrderTerm {
                column: "id",
                collation: Collation::Default,
                direction: Direction::Desc,
            }]
        );
    }

    #[test]
    fn the_shown_columns_and_the_id_are_the_sortable_fields() {
        for (field, column, collation) in [
            ("name", "name", Collation::Hungarian),
            ("kind", "kind", Collation::Default),
            ("parent_name", "parents.name", Collation::Hungarian),
            ("position", "position", Collation::Default),
            ("updated_at", "updated_at", Collation::Default),
            ("id", "id", Collation::Default),
        ] {
            let query = parse(&LIST, Some(&format!("sort={field}"))).expect(field);
            assert_eq!(
                (query.sort.column, query.sort.collation),
                (column, collation)
            );
        }
        for field in ["link", "page_id", "page_title", "parent_id", "Name"] {
            assert_eq!(
                parse(&LIST, Some(&format!("sort={field}"))),
                Err(ListQueryError::Sort),
                "{field}"
            );
        }
    }

    #[test]
    fn the_filters_are_the_ids_the_search_box_a_menucsoport_and_the_top_level() {
        let searched = parse(&LIST, Some("q=r%C3%B3lunk")).expect("the search box");
        assert_eq!(
            searched.filters[0].key.kind.columns(),
            ["name", "link", "pages.title", "parents.name"]
        );
        let group = parse(&LIST, Some("parent_id=7&sort=position&order=ASC")).expect("a group");
        assert_eq!(group.filters[0].key.kind.columns(), ["parent_id"]);
        let top = parse(&LIST, Some("top_level=true")).expect("the top level");
        assert_eq!(top.filters[0].key.kind.columns(), ["parent_id"]);
        assert_eq!(top.filters[0].value, FilterValue::IsNull);
        assert!(!searched.in_trash() && !group.in_trash() && !top.in_trash());
        // The trash filter (ADR 0011 §8) takes the search, the other filters
        // and the sorts of the live list.
        let trashed =
            parse(&LIST, Some("trashed=true&q=tabl&id=7&sort=name")).expect("the trash filter");
        assert!(trashed.in_trash());
        assert_eq!(trashed.sort.column, "name");
        for value in ["false", "", "1"] {
            assert!(
                parse(&LIST, Some(&format!("trashed={value}"))).is_err(),
                "trashed={value}"
            );
        }
        for param in ["kind", "page_id", "deleted", "deleted_at"] {
            assert_eq!(
                parse(&LIST, Some(&format!("{param}=true"))),
                Err(ListQueryError::UnknownFilter(param.to_owned())),
                "{param}"
            );
        }
    }

    /// A node of the menus of the restore's tests.
    fn at(id: i64, parent: Option<i64>, position: i32) -> Node<i64> {
        Node {
            id,
            parent,
            position,
        }
    }

    /// Rólunk (1) with Történet (11) under it, Hírek (2) and an empty
    /// Kapcsolat (3) on the top level.
    fn restore_menu() -> Vec<Node<i64>> {
        vec![
            at(1, None, 0),
            at(2, None, 1),
            at(3, None, 2),
            at(11, Some(1), 0),
        ]
    }

    #[test]
    fn a_trashed_item_comes_back_under_a_live_top_level_parent_or_on_the_top_level() {
        let menu = restore_menu();
        let hidden_page = Some(LinkedPage {
            live: true,
            published: false,
        });
        // On the top level, and under a menücsoport, with or without other
        // items; a hidden page is allowed, as for a save.
        for parent in [None, Some(1), Some(3)] {
            for page in [None, hidden_page] {
                assert_eq!(
                    check_restore(&menu, at(20, parent, 9), page),
                    Ok(()),
                    "{parent:?} {page:?}"
                );
            }
        }
        // Its stored position does not count: it goes last.
        assert_eq!(check_restore(&menu, at(20, Some(1), 0), None), Ok(()));
    }

    #[test]
    fn a_restore_is_refused_for_its_parent_its_depth_and_its_page_in_that_order() {
        let menu = restore_menu();
        let trashed_page = Some(LinkedPage {
            live: false,
            published: true,
        });
        // A parent that no live item is: it is in the trash.
        assert_eq!(
            check_restore(&menu, at(20, Some(4), 0), trashed_page),
            Err(MenuRestoreError::ParentTrashed)
        );
        // Under Történet, which a move took under Rólunk meanwhile: a third
        // level.
        assert_eq!(
            check_restore(&menu, at(20, Some(11), 0), trashed_page),
            Err(MenuRestoreError::MaxDepth)
        );
        // With a live item under it, it is a menücsoport, which no
        // menücsoport takes, while the top level does.
        let mut grouped = menu.clone();
        grouped.push(at(21, Some(20), 0));
        assert_eq!(
            check_restore(&grouped, at(20, Some(3), 0), None),
            Err(MenuRestoreError::MaxDepth)
        );
        assert_eq!(check_restore(&grouped, at(20, None, 0), None), Ok(()));
        // The page last.
        assert_eq!(
            check_restore(&menu, at(20, Some(1), 0), trashed_page),
            Err(MenuRestoreError::PageTrashed)
        );
        assert_eq!(
            check_restore(&menu, at(20, None, 0), trashed_page),
            Err(MenuRestoreError::PageTrashed)
        );
        // A node with the item's id among the live ones is left out: the
        // trashed item counts as the model read it.
        let mut stale = menu.clone();
        stale.push(at(20, Some(11), 0));
        assert_eq!(check_restore(&stale, at(20, Some(1), 0), None), Ok(()));
    }

    #[test]
    fn a_menu_that_is_no_tree_is_a_defect_of_the_rows_not_a_refusal() {
        // Two items under each other: the parent's ancestors never reach the
        // top level.
        let menu = vec![at(1, Some(2), 0), at(2, Some(1), 0)];
        assert_eq!(
            check_restore(&menu, at(20, Some(1), 0), None),
            Err(MenuRestoreError::Defect(TreeMoveError::BrokenAncestry))
        );
        assert!(
            MenuRestoreError::Defect(TreeMoveError::BrokenAncestry)
                .to_string()
                .starts_with("the stored menu")
        );
    }

    proptest! {
        #[test]
        fn a_checked_menu_item_holds_only_what_the_table_takes(
            name in prop_oneof![any::<String>(), "[ A-Za-zÁÉŐőű]{0,110}"],
            kind in proptest::sample::select(MenuItemKind::ALL.to_vec()),
            page_id in proptest::option::of(any::<i64>()),
            link in proptest::option::of(prop_oneof![
                any::<String>(),
                " ?/[a-z0-9/?=#%\\\\-]{0,40} ?",
                " ?(https?|HTTP|ftp)://[a-z0-9.-]{0,20}(/[a-zé ]{0,10})? ?",
                "[ \t]{0,2}",
            ]),
        ) {
            match MenuItemInput::check(&name, kind, page_id, link.as_deref()) {
                Ok(input) => {
                    prop_assert_eq!(input.name(), trim(&name));
                    let name_chars = char_count(input.name());
                    prop_assert!((1..=NAME_MAX_CHARS).contains(&name_chars));
                    prop_assert!(!input.name().contains(NUL));
                    let target = input.target();
                    prop_assert_eq!(target.kind(), kind);
                    // The two shape CHECKs of the table.
                    prop_assert_eq!(target.page_id().is_some(), kind.links_a_page());
                    prop_assert_eq!(target.link().is_some(), !kind.links_a_page());
                    if let Some(stored) = target.link() {
                        prop_assert_eq!(Some(stored), link.as_deref().map(trim));
                        prop_assert!(char_count(stored) <= LINK_MAX_CHARS);
                        prop_assert!(!stored.contains(NUL));
                        prop_assert!(!stored.chars().any(char::is_whitespace));
                        if kind == MenuItemKind::InternalLink {
                            prop_assert!(stored.starts_with('/'));
                            prop_assert!(!stored.starts_with("//"));
                        } else {
                            let url = Url::parse(stored).expect("an address");
                            prop_assert!(["http", "https"].contains(&url.scheme()));
                        }
                    } else {
                        prop_assert_eq!(target.page_id(), page_id);
                        let empty = link.as_deref().is_none_or(|link| trim(link).is_empty());
                        prop_assert!(empty);
                    }
                }
                Err(MenuItemInputError::KindMismatch { field }) => {
                    if kind.links_a_page() {
                        prop_assert_eq!(field, LINK_FIELD);
                    } else {
                        prop_assert_eq!(field, PAGE_ID_FIELD);
                        prop_assert!(page_id.is_some());
                    }
                }
                Err(MenuItemInputError::InternalLinkInvalid) => {
                    prop_assert_eq!(kind, MenuItemKind::InternalLink);
                }
                Err(MenuItemInputError::ExternalLinkInvalid) => {
                    prop_assert_eq!(kind, MenuItemKind::ExternalLink);
                }
                Err(MenuItemInputError::Field(error)) => {
                    prop_assert!([NAME_FIELD, PAGE_ID_FIELD, LINK_FIELD].contains(&error.field));
                }
            }
        }

        #[test]
        fn an_accepted_internal_link_never_leaves_the_site(text in prop_oneof![
            any::<String>(),
            // Path-shaped text, which `any::<String>()` almost never makes:
            // a leading `/`, then perhaps the `/` or `\` that would start
            // another host, then a host or path with the characters that
            // end or bend a path. So both sides of the rule are reached,
            // and an accepted `/\host` would resolve to `host`, not the
            // base's own host.
            "/[/\\\\]?[a-z0-9./\\\\:@?#%-]{0,24}",
        ]) {
            if is_internal_link(&text) {
                // Resolved against the site, as a browser resolves the link,
                // it stays on the site's host.
                let base = Url::parse("https://example.org/information/rolunk").expect("a base");
                let resolved = base.join(&text).expect("a path resolves");
                prop_assert_eq!(resolved.host_str(), Some("example.org"));
                prop_assert_eq!(resolved.scheme(), "https");
            }
        }

        #[test]
        fn an_accepted_external_link_is_an_http_address_with_a_host(text in prop_oneof![
            any::<String>(),
            "(https?|HTTPS?|Https?)://[a-zA-Z0-9.:@\\[\\]%-]{0,24}(/[a-z]{0,6})?",
        ]) {
            if is_external_link(&text) {
                let url = Url::parse(&text).expect("an address");
                prop_assert!(["http", "https"].contains(&url.scheme()));
                prop_assert!(url.host_str().is_some_and(|host| !host.is_empty()));
                prop_assert!(!is_internal_link(&text));
            }
        }

        #[test]
        fn a_parent_is_taken_exactly_when_it_is_live_another_item_and_top_level(
            item in proptest::option::of(1..20_i64),
            parent in proptest::option::of((1..20_i64, any::<bool>(), any::<u8>())),
        ) {
            let parent = parent.map(|(id, live, depth)| ParentItem { id, live, depth });
            let taken = parent.is_some_and(|parent| {
                parent.live && item != Some(parent.id) && parent.depth < MENU_MAX_DEPTH
            });
            prop_assert_eq!(check_parent(item, parent).is_ok(), taken);
        }

        #[test]
        fn a_trashed_item_comes_back_exactly_where_the_menu_takes_it(
            groups in proptest::collection::vec(0..4_usize, 0..6),
            parent_pick in 0..32_usize,
            with_child in any::<bool>(),
            page in proptest::option::of((any::<bool>(), any::<bool>())),
        ) {
            // A two-level menu: menücsoport `g` has the id `g + 1` and its
            // items ids from `100 * (g + 1)`. The trashed item is 1000, which
            // may have kept a live item, 1001, and its parent is a
            // menücsoport, one of their items, a trashed item (999) or the top
            // level.
            let mut menu = Vec::new();
            let mut tops = Vec::new();
            let mut children = Vec::new();
            for (group, count) in (0_i32..).zip(&groups) {
                let id = i64::from(group) + 1;
                menu.push(at(id, None, group));
                tops.push(id);
                for child in 0..*count {
                    let place = i32::try_from(child).expect("a few items");
                    let child_id = 100 * id + i64::from(place);
                    menu.push(at(child_id, Some(id), place));
                    children.push(child_id);
                }
            }
            if with_child {
                menu.push(at(1001, Some(1000), 0));
            }
            let mut choices: Vec<Option<i64>> = vec![None, Some(999)];
            choices.extend(tops.iter().copied().map(Some));
            choices.extend(children.iter().copied().map(Some));
            let parent = choices[parent_pick % choices.len()];
            let page = page.map(|(live, published)| LinkedPage { live, published });
            let parent_depth = match parent {
                None => Some(0_usize),
                Some(id) if tops.contains(&id) => Some(1),
                Some(id) if children.contains(&id) => Some(2),
                Some(_) => None,
            };
            let height = if with_child { 2 } else { 1 };
            let expected = match parent_depth {
                None => Err(MenuRestoreError::ParentTrashed),
                Some(depth) if depth + height > usize::from(MENU_MAX_DEPTH) => {
                    Err(MenuRestoreError::MaxDepth)
                }
                Some(_) if page.is_some_and(|page| !page.live) => {
                    Err(MenuRestoreError::PageTrashed)
                }
                Some(_) => Ok(()),
            };
            prop_assert_eq!(check_restore(&menu, at(1000, parent, 5), page), expected);
        }

        #[test]
        fn stored_positions_that_cannot_be_renumbered_refuse_no_parent(
            position in any::<i32>(),
            repeated in any::<bool>(),
        ) {
            let error = if repeated {
                MoveError::RepeatedPosition { position }
            } else {
                MoveError::NegativePosition { position }
            };
            prop_assert_eq!(MenuMoveError::of_tree(&TreeMoveError::Positions(error)), None);
        }

        #[test]
        fn a_moves_entry_has_details_exactly_when_the_parent_changes(
            old_parent in proptest::option::of(any::<i64>()),
            other_parent in proptest::option::of(any::<i64>()),
            same in any::<bool>(),
        ) {
            // Half the cases keep the parent, which two random ones rarely
            // would.
            let new_parent = if same { old_parent } else { other_parent };
            let details = move_entry_details(old_parent, new_parent);
            prop_assert_eq!(details.is_some(), old_parent != new_parent);
            if let Some(details) = details {
                // The two parents and nothing else, each an id or null.
                prop_assert_eq!(
                    Value::Object(details),
                    json!({"old_parent_id": old_parent, "new_parent_id": new_parent})
                );
            }
        }

        #[test]
        fn what_a_move_stores_reads_back_as_its_parents_for_its_entry_alone(
            // The ids that a menu item can have (bigserial, at least 1) and
            // that every JSON client reads exactly (ADR 0005 §3).
            old_parent in proptest::option::of(1..=v1_params::MAX_ID),
            new_parent in proptest::option::of(1..=v1_params::MAX_ID),
            action in proptest::sample::select(Action::ALL.to_vec()),
            entity_type in proptest::option::of(
                prop_oneof![Just("menu_items".to_owned()), "[a-z_]{0,12}"]
            ),
        ) {
            prop_assume!(old_parent != new_parent);
            let details = move_entry_details(old_parent, new_parent).map(Value::Object);
            let read = moved_parents(entity_type.as_deref(), action, details.as_ref());
            let named = entity_type.as_deref() == Some("menu_items") && action == Action::Reorder;
            prop_assert_eq!(read, named.then_some(MovedParents { old_parent, new_parent }));
            if let Some(parents) = read {
                prop_assert_eq!(
                    parents.ids().collect::<Vec<_>>(),
                    old_parent.into_iter().chain(new_parent).collect::<Vec<_>>()
                );
            }
        }

        #[test]
        fn details_that_no_move_wrote_name_no_parents(
            old in prop_oneof![
                Just(Value::Null),
                (1..=v1_params::MAX_ID).prop_map(Value::from),
                // The new parent's id, so that equal parents come up often.
                Just(Value::from(7)),
                any::<i64>().prop_map(Value::from),
                any::<u64>().prop_map(Value::from),
                any::<String>().prop_map(Value::from),
                any::<bool>().prop_map(Value::from),
                any::<f64>().prop_filter("not whole", |x| x.fract() != 0.0).prop_map(Value::from),
            ],
            new_is_id in any::<bool>(),
            keep_new in any::<bool>(),
        ) {
            // A member that is missing, a string, a boolean, a fraction or an
            // id outside 1 to 2^53 − 1 names nothing, and neither do two
            // equal parents; an id in that range or null names a parent.
            let new_parent = new_is_id.then_some(7);
            let mut details = Map::new();
            details.insert(MOVE_OLD_PARENT_KEY.to_owned(), old.clone());
            if keep_new {
                details.insert(MOVE_NEW_PARENT_KEY.to_owned(), Value::from(new_parent));
            }
            // `Some(None)` for the top level, as `moved_parents` reads it.
            let old_parent = if old.is_null() {
                Some(None)
            } else {
                old.as_i64()
                    .filter(|id| (1..=v1_params::MAX_ID).contains(id))
                    .map(Some)
            };
            let expected = old_parent
                .filter(|old_parent| keep_new && *old_parent != new_parent)
                .map(|old_parent| MovedParents { old_parent, new_parent });
            let read = moved_parents(
                Some("menu_items"),
                Action::Reorder,
                Some(&Value::Object(details)),
            );
            prop_assert_eq!(read, expected);
        }

        #[test]
        fn a_revision_of_any_menu_item_reads_back_as_itself(
            name in any::<String>(),
            kind in proptest::sample::select(MenuItemKind::ALL.to_vec()),
            page_id in any::<Option<i64>>(),
            link in any::<Option<String>>(),
        ) {
            let revision = MenuItemRevision { name, kind: kind.as_str().to_owned(), page_id, link };
            let stored = snapshot_object(&revision).expect("the allow-list");
            prop_assert_eq!(
                read_snapshot::<MenuItemRevision>(1, Value::Object(stored)),
                Ok(revision)
            );
        }

        #[test]
        fn every_sort_of_the_menu_item_list_ends_on_the_id(
            key in proptest::sample::select(LIST.sort_keys.to_vec()),
            direction in proptest::sample::select(Direction::ALL.to_vec()),
        ) {
            let query = parse(&LIST, Some(&format!("sort={}&order={direction}", key.field)))
                .expect("accepted");
            prop_assert_eq!(query.order().last().map(|term| term.column), Some("id"));
        }
    }
}
