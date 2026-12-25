/**
 * The „Információk menü” screen (parity MENU-01, MENU-03; ADR 0018 §3.4):
 * the menu items in the generic tree screen of
 * `src/components/tree/TreeWithDetails.tsx`, capped at the menu's two
 * levels ({@link MENU_MAX_DEPTH}), with the item's edit and create forms
 * (`./MenuItemForm.tsx`) in its details pane, and its trash. It replaces the
 * flat list of the items.
 *
 * The generic screen holds the tree, the pane, the addresses and the
 * new-item buttons; this module supplies only what is the menu's own:
 *
 * - the menücsoportok on the top level and their items under them, each
 *   list in the public menu's order (`GET /api/admin/menu-items/tree`), so
 *   only a top-level item offers „Új menüpont ide: …”, and the new item goes
 *   last into it (ADR 0018 §3.3);
 * - under each item's name, where it leads: the page's title (its id while
 *   the title is unknown) or the link;
 * - the badges (ADR 0018 §3.4): „Rejtett oldal” on an item whose page the
 *   public site does not serve, and „Üres menücsoport” on a top-level item
 *   with no item in it, which the public site would show as a menücsoport
 *   that opens nothing;
 * - the texts, in `resources.menu_items.tree` of `hu.ts`.
 *
 * „Fel” and „Le” on the selected item move it among the items of its
 * menücsoport, or a menücsoport among the others, which is its place in the
 * public menu; „Beljebb” puts it last into the menücsoport above it, and
 * „Kijjebb” takes an item out of its menücsoport, right after it on the top
 * level (parity MENU-03, `POST /api/admin/menu-items/{id}/move`). The generic
 * screen holds them too, and disables every move that would make a third
 * level ({@link MENU_MAX_DEPTH}): a menücsoport with items cannot go into
 * another. Every item can also be dragged by its handle, to a place before or
 * after another item or into a menücsoport, within the same two levels. The
 * badges read the tree that the screen shows, so they follow a move at once:
 * the menücsoport that lost its last item says so before the server answers.
 *
 * „Lomtár” in the header, for an account that may restore items, shows the
 * items in the trash in place of the tree (`./MenuTrashList.tsx`, ADR 0011
 * §8); „Törlés” on an item's edit form moves it there, which the server
 * refuses for a menücsoport that live items are in (`menu.has_children`,
 * ADR 0018 §3.3), and the notice of a delete offers „Visszavonás”. The tree
 * is read again after every step of the trash: a delete closes the gap that
 * the item leaves, and a restore puts it last into its menücsoport.
 */
import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import type { TreeNodeState } from "@/components/tree/Tree"
import {
  TreeWithDetails,
  type TreeTrash,
  type TreeWithDetailsMessages,
} from "@/components/tree/TreeWithDetails"
import { Badge } from "@/components/ui/badge"
import { useT } from "@/i18n/keys"

import { MenuItemCreate, MenuItemEdit } from "./MenuItemForm"
import {
  MENU_ITEMS_RESOURCE,
  MENU_MAX_DEPTH,
  menuItemTarget,
} from "./menu-item-handlers"
import { MenuTrashList } from "./MenuTrashList"

/** The screen's texts. */
const MESSAGES: TreeWithDetailsMessages = {
  label: "resources.menu_items.tree.label",
  newTopLevel: "resources.menu_items.tree.new_top_level",
  newChild: "resources.menu_items.tree.new_child",
  pick: "resources.menu_items.tree.pick",
  empty: "resources.menu_items.tree.empty",
  failed: "resources.menu_items.tree.failed",
}

/** The trash, which the header's „Lomtár” opens in place of the tree. */
const TRASH: TreeTrash = {
  list: MenuTrashList,
  back: "resources.menu_items.tree.back",
}

/**
 * The badges after an item's name.
 *
 * @param props - the node.
 * @returns the badges that apply, or nothing.
 */
function MenuBadges({ node }: TreeNodeState<MenuItemResponse>) {
  const t = useT()
  const item = node.record
  return (
    <>
      {item.page_hidden ? (
        <Badge
          variant="outline"
          title={t("resources.menu_items.page_hidden_help")}
        >
          {t("resources.menu_items.page_hidden")}
        </Badge>
      ) : null}
      {/* The top level as the item states it: one whose parent is not
          live is shown there too, but is no menücsoport. */}
      {item.parent_id === null && node.children.length === 0 ? (
        <Badge
          variant="outline"
          title={t("resources.menu_items.tree.no_children_help")}
        >
          {t("resources.menu_items.tree.no_children")}
        </Badge>
      ) : null}
    </>
  )
}

/**
 * The list screen of the `menu_items` resource, which also holds its create
 * and edit forms.
 *
 * @returns the page.
 */
export function MenuTree() {
  return (
    <TreeWithDetails<MenuItemResponse>
      resource={MENU_ITEMS_RESOURCE}
      maxDepth={MENU_MAX_DEPTH}
      messages={MESSAGES}
      nodeName={(item) => item.name}
      nodeDescription={menuItemTarget}
      renderBadges={(state) => <MenuBadges {...state} />}
      create={MenuItemCreate}
      edit={MenuItemEdit}
      trash={TRASH}
    />
  )
}
