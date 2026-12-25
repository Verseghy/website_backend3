//! Which menu items the public read API shows, and where (public-api.md §3,
//! §6.8, §7.11; ADR 0018 §3.5; DEC-4b; parity PUB-10).
//!
//! [`public_menu`] makes the menu of the information pages out of the live
//! menu items, which `models::menu_items::Model::live_public_menu` reads in
//! one query. The query leaves out the items in the trash and gives the slug
//! of a linked page only while the public API shows that page
//! (`super::public_pages`); everything else is decided here:
//!
//! - **An item that is not shown hides everything under it.** The menu is
//!   built from the top level down, so a live item whose parent is in the
//!   trash, or not shown for another reason, is never reached.
//! - **A `page_link` needs its page**: without a visible page the item is
//!   left out, because the site would link `/information/null` (DEC-4b). An
//!   `internal_link` or an `external_link` depends on no page.
//! - **Two levels** ([`MENU_MAX_DEPTH`]). A [`Branch`] holds [`PublicItem`]s
//!   and these hold none, so no answer can have a third level. The save and
//!   the move refuse to make one, but no constraint of the table does: an
//!   item that someone wrote there by hand is left out and reported.
//! - **Siblings** are in the order of their position, then of their id, as
//!   the admin's tree shows them (`super::tree::sibling_order`).
//! - **A link must have the form that a save asks of the item's kind**
//!   ([`is_internal_link`], [`is_external_link`]: the save's own checks of the
//!   form, so the two cannot drift). The table has no CHECK on the form of
//!   `link`, so a row written by hand could hold a `javascript:` address,
//!   which the site would put into an `href`. Such an item is left out like
//!   one without a page, and reported. The lengths that a save limits
//!   (`super::menu::NAME_MAX_CHARS`, `super::menu::LINK_MAX_CHARS`) are not
//!   checked again: a longer text of a row written by hand is no danger to the
//!   site.
//!
//! What is left out because the stored row is wrong, not because of what an
//! editor chose, is in [`PublicMenu::left_out`], for the caller to log. A row
//! that the CHECKs of the table refuse, an unknown kind or a link item
//! without a link, is a [`BrokenItem`]: the table is not the one that the
//! migrations made, so the caller answers an error instead of a menu.

use std::collections::BTreeMap;

use super::menu::{MENU_MAX_DEPTH, MenuItemKind, is_external_link, is_internal_link};

/// A live menu item with what the public menu needs of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredItem {
    /// `menu_items.id`.
    pub id: i64,
    /// `menu_items.name`.
    pub name: String,
    /// `menu_items.kind`, as stored.
    pub kind: String,
    /// `menu_items.link`; `None` for a page link.
    pub link: Option<String>,
    /// `menu_items.parent_id`; `None` for a top-level item.
    pub parent_id: Option<i64>,
    /// `menu_items.position`.
    pub position: i32,
    /// The slug of the linked page while the public API shows that page;
    /// `None` for a hidden, trashed or missing page, and for the link kinds.
    pub page_slug: Option<String>,
}

/// Where a menu item of the public menu leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicTarget {
    /// The visible page with this slug.
    Page(String),
    /// This path of the public site.
    Internal(String),
    /// This address of another site.
    External(String),
}

/// A menu item that the public API shows, without its place in the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicItem {
    /// The menu item's id.
    pub id: i64,
    /// The label that the site shows.
    pub name: String,
    /// Where the item leads.
    pub target: PublicTarget,
}

/// A top-level item with the items under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// The top-level item.
    pub root: PublicItem,
    /// The items under it, in the menu's order; empty for none.
    pub children: Vec<PublicItem>,
}

/// Why a live menu item is not shown although no editor hid it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeftOutReason {
    /// The stored link does not have the form that a save asks of the item's
    /// kind.
    UnusableLink,
    /// The item is under an item of the menu's last level.
    TooDeep,
}

impl LeftOutReason {
    /// The reason's fixed name, for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnusableLink => "unusable_link",
            Self::TooDeep => "too_deep",
        }
    }
}

/// A live menu item that is not shown because its row is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftOut {
    /// The menu item's id.
    pub id: i64,
    /// What is wrong with it.
    pub reason: LeftOutReason,
}

/// The public menu ([`public_menu`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicMenu {
    /// The top-level items with the items under them, in the menu's order.
    pub branches: Vec<Branch>,
    /// The items that are not shown because their rows are wrong.
    pub left_out: Vec<LeftOut>,
}

/// A stored menu item that the CHECKs of the `menu_items` table refuse. The
/// messages name the row, never its name or its link.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrokenItem {
    /// The kind is none of [`MenuItemKind`]'s.
    #[error("menu item {id} has the kind {kind:?}, which the menu_items_kind_known CHECK refuses")]
    UnknownKind {
        /// The menu item's id.
        id: i64,
        /// The stored kind.
        kind: String,
    },
    /// A link item has no link.
    #[error(
        "menu item {id} is a link without a link, which the menu_items_other_kinds_have_link \
         CHECK refuses"
    )]
    NoLink {
        /// The menu item's id.
        id: i64,
    },
}

/// The menu that the public API shows (the module documentation has the
/// rules).
///
/// - `items`: every live menu item, in any order. Rows that hang on a cycle
///   are never reached from the top level, so they end nowhere and loop
///   nowhere.
///
/// # Errors
///
/// The [`BrokenItem`] of the first item, in the menu's order, that the
/// table's CHECKs refuse; an item under one that is not shown is not looked
/// at.
pub fn public_menu(items: Vec<StoredItem>) -> Result<PublicMenu, BrokenItem> {
    // A root and its children are the whole menu. A deeper one needs a
    // recursive walk here, and a `Branch` that holds branches.
    const _: () = assert!(MENU_MAX_DEPTH == 2, "build every level");

    let mut by_parent: BTreeMap<Option<i64>, Vec<StoredItem>> = BTreeMap::new();
    for item in items {
        by_parent.entry(item.parent_id).or_default().push(item);
    }
    for siblings in by_parent.values_mut() {
        siblings.sort_by_key(|item| (item.position, item.id));
    }

    let mut menu = PublicMenu::default();
    for root in by_parent.remove(&None).unwrap_or_default() {
        let under_root = by_parent.remove(&Some(root.id)).unwrap_or_default();
        let Some(root) = shown(root, &mut menu.left_out)? else {
            continue;
        };
        let mut children = Vec::with_capacity(under_root.len());
        for child in under_root {
            let too_deep = by_parent.remove(&Some(child.id)).unwrap_or_default();
            let Some(child) = shown(child, &mut menu.left_out)? else {
                continue;
            };
            menu.left_out.extend(too_deep.iter().map(|item| LeftOut {
                id: item.id,
                reason: LeftOutReason::TooDeep,
            }));
            children.push(child);
        }
        menu.branches.push(Branch { root, children });
    }
    Ok(menu)
}

/// The item as the public menu shows it, or `None` for one that it leaves
/// out: a `page_link` without a visible page, or an item whose link does not
/// have the form of its kind, which is added to `left_out`.
///
/// - `item`: the stored item, of a level that the menu shows.
/// - `left_out`: the items left out so far because of their rows.
///
/// # Errors
///
/// The [`BrokenItem`] when the table's CHECKs refuse the item.
fn shown(item: StoredItem, left_out: &mut Vec<LeftOut>) -> Result<Option<PublicItem>, BrokenItem> {
    let StoredItem {
        id,
        name,
        kind,
        link,
        page_slug,
        ..
    } = item;
    let Some(kind) = MenuItemKind::from_stored(&kind) else {
        return Err(BrokenItem::UnknownKind { id, kind });
    };
    let target = match kind {
        MenuItemKind::PageLink => page_slug.map(PublicTarget::Page),
        MenuItemKind::InternalLink | MenuItemKind::ExternalLink => {
            let link = link.ok_or(BrokenItem::NoLink { id })?;
            let target = if kind == MenuItemKind::InternalLink {
                is_internal_link(&link).then_some(PublicTarget::Internal(link))
            } else {
                is_external_link(&link).then_some(PublicTarget::External(link))
            };
            if target.is_none() {
                left_out.push(LeftOut {
                    id,
                    reason: LeftOutReason::UnusableLink,
                });
            }
            target
        }
    };
    Ok(target.map(|target| PublicItem { id, name, target }))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        menu::{LINK_MAX_CHARS, MenuItemInput},
        tree::{Sibling, sibling_order},
    };

    /// A live `page_link` to a visible page, whose slug is `page-<id>`.
    fn page_link(id: i64, parent_id: Option<i64>, position: i32) -> StoredItem {
        StoredItem {
            id,
            name: format!("Menüpont {id}"),
            kind: "page_link".to_owned(),
            link: None,
            parent_id,
            position,
            page_slug: Some(format!("page-{id}")),
        }
    }

    /// A live link item of `kind` to `link`.
    fn link(id: i64, parent_id: Option<i64>, kind: MenuItemKind, link: &str) -> StoredItem {
        StoredItem {
            kind: kind.as_str().to_owned(),
            link: Some(link.to_owned()),
            page_slug: None,
            ..page_link(id, parent_id, i32::try_from(id).expect("a small id"))
        }
    }

    /// The menu's ids: each root with its children.
    fn ids(menu: &PublicMenu) -> Vec<(i64, Vec<i64>)> {
        menu.branches
            .iter()
            .map(|branch| {
                (
                    branch.root.id,
                    branch.children.iter().map(|child| child.id).collect(),
                )
            })
            .collect()
    }

    fn menu(items: Vec<StoredItem>) -> PublicMenu {
        public_menu(items).expect("no broken item")
    }

    #[test]
    fn each_kind_leads_to_its_own_target() {
        let menu = menu(vec![
            page_link(1, None, 0),
            link(2, Some(1), MenuItemKind::InternalLink, "/misc/colleagues"),
            link(
                3,
                Some(1),
                MenuItemKind::ExternalLink,
                "https://example.org/a",
            ),
        ]);
        assert_eq!(
            menu,
            PublicMenu {
                branches: vec![Branch {
                    root: PublicItem {
                        id: 1,
                        name: "Menüpont 1".to_owned(),
                        target: PublicTarget::Page("page-1".to_owned()),
                    },
                    children: vec![
                        PublicItem {
                            id: 2,
                            name: "Menüpont 2".to_owned(),
                            target: PublicTarget::Internal("/misc/colleagues".to_owned()),
                        },
                        PublicItem {
                            id: 3,
                            name: "Menüpont 3".to_owned(),
                            target: PublicTarget::External("https://example.org/a".to_owned()),
                        },
                    ],
                }],
                left_out: vec![],
            }
        );
    }

    #[test]
    fn siblings_go_by_position_and_then_by_id() {
        // The rows come in no order; two pairs hold one position, which the
        // sibling index keeps out of the table.
        let menu = menu(vec![
            page_link(9, None, 1),
            page_link(8, None, 1),
            page_link(7, None, 2),
            page_link(3, Some(8), -4),
            page_link(2, Some(8), 5),
            page_link(1, Some(8), 5),
            page_link(4, Some(8), 0),
        ]);
        assert_eq!(
            ids(&menu),
            [(8, vec![3, 4, 1, 2]), (9, vec![]), (7, vec![])]
        );
    }

    #[test]
    fn a_page_link_without_a_visible_page_is_left_out_with_its_children() {
        let hidden = |item: StoredItem| StoredItem {
            page_slug: None,
            ..item
        };
        let menu = menu(vec![
            hidden(page_link(1, None, 0)),
            page_link(2, Some(1), 0),
            link(3, Some(1), MenuItemKind::InternalLink, "/a"),
            page_link(4, None, 1),
            hidden(page_link(5, Some(4), 0)),
            page_link(6, Some(4), 1),
        ]);
        assert_eq!(ids(&menu), [(4, vec![6])]);
        // An editor's choice, not a wrong row: nothing to report.
        assert_eq!(menu.left_out, []);
    }

    #[test]
    fn a_link_at_the_top_level_depends_on_no_page() {
        let menu = menu(vec![
            link(1, None, MenuItemKind::InternalLink, "/a"),
            page_link(2, Some(1), 0),
            link(3, None, MenuItemKind::ExternalLink, "http://example.org"),
        ]);
        assert_eq!(ids(&menu), [(1, vec![2]), (3, vec![])]);
    }

    #[test]
    fn an_item_whose_parent_was_not_read_is_left_out() {
        // The parent, 90, is in the trash, so the query did not return it;
        // 4 and 5 are each other's parent and 6 is its own.
        let menu = menu(vec![
            page_link(1, None, 0),
            page_link(2, Some(90), 0),
            page_link(3, Some(2), 0),
            page_link(4, Some(5), 0),
            page_link(5, Some(4), 0),
            page_link(6, Some(6), 0),
        ]);
        assert_eq!(ids(&menu), [(1, vec![])]);
        assert_eq!(menu.left_out, []);
    }

    #[test]
    fn a_third_level_is_left_out_and_reported() {
        let menu = menu(vec![
            page_link(1, None, 0),
            page_link(2, Some(1), 0),
            page_link(3, Some(2), 0),
            page_link(4, Some(3), 0),
        ]);
        assert_eq!(ids(&menu), [(1, vec![2])]);
        assert_eq!(
            menu.left_out,
            [LeftOut {
                id: 3,
                reason: LeftOutReason::TooDeep
            }]
        );
        assert_eq!(LeftOutReason::TooDeep.as_str(), "too_deep");
    }

    #[test]
    fn a_link_that_no_save_accepts_is_left_out_with_its_children_and_reported() {
        for (kind, address) in [
            (MenuItemKind::ExternalLink, "javascript:alert(1)"),
            (MenuItemKind::ExternalLink, " javascript:alert(1)"),
            (MenuItemKind::ExternalLink, "data:text/html,a"),
            (MenuItemKind::ExternalLink, "/misc/colleagues"),
            (MenuItemKind::InternalLink, "javascript:alert(1)"),
            (MenuItemKind::InternalLink, "//example.org"),
            (MenuItemKind::InternalLink, "https://example.org"),
            (MenuItemKind::InternalLink, ""),
        ] {
            let menu = menu(vec![
                link(1, None, kind, address),
                page_link(2, Some(1), 0),
                page_link(3, None, 9),
                link(4, Some(3), kind, address),
            ]);
            assert_eq!(ids(&menu), [(3, vec![])], "{kind:?} {address:?}");
            let left_out = [1, 4].map(|id| LeftOut {
                id,
                reason: LeftOutReason::UnusableLink,
            });
            assert_eq!(menu.left_out, left_out, "{kind:?} {address:?}");
        }
        assert_eq!(LeftOutReason::UnusableLink.as_str(), "unusable_link");
    }

    #[test]
    fn a_link_longer_than_a_save_takes_goes_out_as_stored() {
        // Only the form is checked again, never the length.
        let address = format!("/{}", "a".repeat(LINK_MAX_CHARS));
        let kind = MenuItemKind::InternalLink;
        assert!(MenuItemInput::check("Menüpont", kind, None, Some(&address)).is_err());
        let menu = menu(vec![link(1, None, kind, &address)]);
        assert_eq!(
            menu.branches[0].root.target,
            PublicTarget::Internal(address)
        );
        assert_eq!(menu.left_out, []);
    }

    #[test]
    fn a_row_that_the_checks_refuse_is_an_error_that_names_it() {
        let unknown = StoredItem {
            kind: "mail_link".to_owned(),
            ..page_link(7, None, 0)
        };
        assert_eq!(
            public_menu(vec![unknown.clone()])
                .expect_err("an unknown kind")
                .to_string(),
            "menu item 7 has the kind \"mail_link\", which the menu_items_kind_known CHECK refuses"
        );
        for kind in [MenuItemKind::InternalLink, MenuItemKind::ExternalLink] {
            let bare = StoredItem {
                link: None,
                ..link(8, Some(1), kind, "")
            };
            assert_eq!(
                public_menu(vec![page_link(1, None, 0), bare])
                    .expect_err("a link item without a link")
                    .to_string(),
                "menu item 8 is a link without a link, which the \
                 menu_items_other_kinds_have_link CHECK refuses"
            );
        }
        // Under an item that is not shown, it is not looked at.
        let under_hidden = StoredItem {
            parent_id: Some(90),
            ..unknown
        };
        assert_eq!(public_menu(vec![under_hidden]), Ok(PublicMenu::default()));
    }

    #[test]
    fn no_items_are_an_empty_menu() {
        assert_eq!(menu(vec![]), PublicMenu::default());
    }

    /// Any live items, with parents that may be missing, wrong or on a
    /// cycle, a few of them unusable or without a visible page.
    fn any_items() -> impl Strategy<Value = Vec<StoredItem>> {
        let item = (
            proptest::option::of(1_i64..=14),
            -2_i32..4,
            any::<bool>(),
            0_usize..5,
        );
        proptest::collection::vec(item, 0..14).prop_map(|items| {
            (1_i64..)
                .zip(items)
                .map(|(id, (parent_id, position, has_page, target))| {
                    let item = match target {
                        0 => link(id, parent_id, MenuItemKind::InternalLink, "/a"),
                        1 => link(
                            id,
                            parent_id,
                            MenuItemKind::ExternalLink,
                            "https://a.example",
                        ),
                        2 => link(id, parent_id, MenuItemKind::ExternalLink, "javascript:a"),
                        _ => StoredItem {
                            page_slug: has_page.then(|| "a".to_owned()),
                            ..page_link(id, parent_id, 0)
                        },
                    };
                    StoredItem { position, ..item }
                })
                .collect()
        })
    }

    proptest! {
        /// Exactly the usable items whose parent is the top level or a shown
        /// root are shown, each once, under its own parent and in the order
        /// of the admin's tree, whatever the order of the rows.
        #[test]
        fn the_menu_holds_exactly_the_shown_items_in_order(
            (items, shuffled) in any_items()
                .prop_flat_map(|items| (Just(items.clone()), Just(items).prop_shuffle())),
        ) {
            let usable = |item: &&StoredItem| {
                item.page_slug.is_some()
                    || item.link.as_deref().is_some_and(|link| link != "javascript:a")
            };
            let under = |parent: Option<i64>| {
                let siblings: Vec<Sibling<i64>> = items
                    .iter()
                    .filter(|item| item.parent_id == parent)
                    .filter(usable)
                    .map(|item| Sibling { id: item.id, position: item.position })
                    .collect();
                sibling_order(&siblings)
            };
            let expected: Vec<(i64, Vec<i64>)> = under(None)
                .into_iter()
                .map(|root| (root, under(Some(root))))
                .collect();
            let menu = public_menu(shuffled).expect("no broken item");
            prop_assert_eq!(ids(&menu), expected);
            // Nothing is both shown and reported, nor reported twice.
            let reported: BTreeSet<i64> = menu.left_out.iter().map(|item| item.id).collect();
            prop_assert_eq!(reported.len(), menu.left_out.len());
            for (root, children) in ids(&menu) {
                prop_assert!(!reported.contains(&root));
                prop_assert!(children.iter().all(|child| !reported.contains(child)));
            }
        }
    }
}
