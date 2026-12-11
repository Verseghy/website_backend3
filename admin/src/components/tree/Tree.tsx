/**
 * The generic tree of ADR 0018 §3.4: flat records with `id`, `parent_id`
 * and `position` shown nested, with expand and collapse per node and an
 * optional depth cap. A screen fills in what each node shows and offers
 * (its link, its badges, its buttons); the tree knows no resource. It is
 * built only from ADR 0018 §3.4 and from public documentation (the
 * clean-room rule there); no `@react-admin/*` package is involved.
 *
 * Why nested lists and not an ARIA `tree`: the nodes are links to their
 * own addresses and carry buttons of their own, which a `treeitem` cannot
 * hold. So the tree follows the disclosure navigation pattern of the
 * WAI-ARIA Authoring Practices: a `nav` landmark of nested lists, each node
 * with children behind a button whose `aria-expanded` says whether they are
 * shown and whose `aria-controls` names their list. Tab moves through the
 * links and buttons as everywhere else, and the browser's „open in a new
 * tab” works, as in the media library's folder tree.
 *
 * Expand and collapse: a small tree (at most {@link SMALL_TREE_NODES}
 * nodes) starts fully expanded, as ADR 0018 §3.4 asks; a larger one starts
 * with only the way to the selected node open. What the user opens or
 * closes is kept while the tree is shown, also when its records are read
 * again. When the selection moves to a node under a closed one, the way to
 * it opens, so the selected node is always in view; so it does when the
 * selected node arrives later than the address that names it, or comes to
 * sit under another node.
 *
 * The tree tells a screen whether each node may take a child under the
 * depth cap (`canHaveChildren` of `./tree-model.ts`), for its new-child
 * button. `./TreeWithDetails.tsx` is the screen around it that ADR 0018
 * §3.4 describes, with the details pane and the new-item buttons.
 */
import { ChevronDown, ChevronRight } from "lucide-react"
import type { Identifier } from "ra-core"
import { useId, useMemo, useState, type ReactNode } from "react"

import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { cn } from "@/lib/utils"

import {
  ancestorKeys,
  buildTree,
  canHaveChildren,
  treeIdPart,
  treeKey,
  type TreeNode,
  type TreeRecord,
} from "./tree-model"

/**
 * The most nodes for which a tree starts fully expanded. The Információk
 * menü holds a few dozen items (ADR 0018 §3.3).
 */
export const SMALL_TREE_NODES = 100

/** What the tree tells a screen about one node it renders. */
export interface TreeNodeState<R extends TreeRecord> {
  /** The node, with its record, depth and children. */
  readonly node: TreeNode<R>
  /** Whether it is the selected node. */
  readonly selected: boolean
  /**
   * Whether the depth cap lets it take a child; under a cap, never a node
   * whose depth is not its record's own (`canHaveChildren` of
   * `./tree-model.ts`).
   */
  readonly canHaveChildren: boolean
}

/** Props of {@link Tree}. */
export interface TreeProps<R extends TreeRecord> {
  /** The flat records, in any order. */
  readonly records: readonly R[]
  /**
   * The depth cap: the deepest a node may be, 1 being the top level
   * (ADR 0018 §3.2). By default the tree has any depth.
   */
  readonly maxDepth?: number
  /** The id of the selected node, as a record or an address holds it. */
  readonly selectedId?: Identifier
  /** The accessible name of the tree's navigation landmark, translated. */
  readonly label: string
  /**
   * A node's name, for the label of its expand button.
   *
   * @param record - the node's record.
   */
  readonly nodeName: (record: R) => string
  /**
   * What a node shows: its name or link, and anything beside it.
   *
   * @param state - the node and what the tree knows of it.
   */
  readonly renderNode: (state: TreeNodeState<R>) => ReactNode
  /**
   * The node's buttons, after what it shows, such as a new child's.
   *
   * @param state - the node and what the tree knows of it.
   */
  readonly renderActions?: (state: TreeNodeState<R>) => ReactNode
}

/** What every node of one tree shares, passed down to {@link TreeItem}. */
interface TreeContext<R extends TreeRecord> {
  readonly idPrefix: string
  readonly maxDepth: number | undefined
  readonly selectedKey: string | undefined
  readonly isOpen: (node: TreeNode<R>) => boolean
  readonly setOpen: (key: string, open: boolean) => void
  readonly nodeName: TreeProps<R>["nodeName"]
  readonly renderNode: TreeProps<R>["renderNode"]
  readonly renderActions: TreeProps<R>["renderActions"]
}

/**
 * One node: its expand button (or the button's room, so the names line up),
 * what the screen shows of it, its buttons, and the list of its children.
 *
 * @param props.node - the node.
 * @param props.tree - what the tree's nodes share.
 * @returns the list item.
 */
function TreeItem<R extends TreeRecord>({
  node,
  tree,
}: {
  readonly node: TreeNode<R>
  readonly tree: TreeContext<R>
}) {
  const t = useT()
  const state: TreeNodeState<R> = {
    node,
    selected: node.key === tree.selectedKey,
    canHaveChildren: canHaveChildren(node, tree.maxDepth),
  }
  const hasChildren = node.children.length > 0
  const open = hasChildren && tree.isOpen(node)
  // From the record's id, not the node's place: when a new read of the
  // records drops or adds a node before this one, its list keeps its id,
  // and an id read before still names this node's list, never another's.
  const groupId = `${tree.idPrefix}-${treeIdPart(node.key)}`
  const Chevron = open ? ChevronDown : ChevronRight
  return (
    <li>
      <div
        className={cn(
          "flex items-start gap-1 rounded-md px-1 py-0.5",
          state.selected && "bg-muted"
        )}
      >
        {hasChildren ? (
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            className="shrink-0"
            aria-expanded={open}
            aria-controls={groupId}
            aria-label={t("tree.toggle", { name: tree.nodeName(node.record) })}
            onClick={() => tree.setOpen(node.key, !open)}
          >
            <Chevron aria-hidden />
          </Button>
        ) : (
          <span aria-hidden className="size-8 shrink-0" />
        )}
        <div className="min-w-0 flex-1 py-1">{tree.renderNode(state)}</div>
        {tree.renderActions?.(state)}
      </div>
      {hasChildren ? (
        // Always in the DOM, hidden while closed, so that the button's
        // aria-controls names an element in either state.
        <ul id={groupId} hidden={!open} className="ml-5 border-l pl-2">
          {node.children.map((child) => (
            <TreeItem key={child.key} node={child} tree={tree} />
          ))}
        </ul>
      ) : null}
    </li>
  )
}

/**
 * The tree.
 *
 * @param props - see {@link TreeProps}.
 * @returns the navigation landmark with the nested lists.
 */
export function Tree<R extends TreeRecord>({
  records,
  maxDepth,
  selectedId,
  label,
  nodeName,
  renderNode,
  renderActions,
}: TreeProps<R>) {
  const idPrefix = useId()
  const built = useMemo(() => buildTree(records), [records])
  const small = built.nodes.size <= SMALL_TREE_NODES
  const selectedKey = selectedId === undefined ? undefined : treeKey(selectedId)
  const selectedWay = useMemo(
    () =>
      new Set(
        selectedKey === undefined ? [] : ancestorKeys(built, selectedKey)
      ),
    [built, selectedKey]
  )
  // What the user chose per node; a node without a choice follows the
  // tree's default.
  const [choices, setChoices] = useState<ReadonlyMap<string, boolean>>(
    () => new Map()
  )
  // A new selection opens the way to it: the choices that closed a node on
  // that way are forgotten. A selection is new when its key or its way
  // changed, not its key alone: an address can name a node before the node
  // is read (a create saved with „Mentés és szerkesztés” leads to the new
  // record while the tree is read again), and its way opens once it is
  // there. Adjusted while rendering, as React advises for state that follows
  // a prop, so the selected node never shows hidden for a frame.
  const selection = JSON.stringify([selectedKey ?? null, [...selectedWay]])
  const [shownSelection, setShownSelection] = useState(selection)
  if (shownSelection !== selection) {
    setShownSelection(selection)
    if ([...selectedWay].some((key) => choices.get(key) === false)) {
      setChoices((previous) => {
        const next = new Map(previous)
        for (const key of selectedWay) {
          next.delete(key)
        }
        return next
      })
    }
  }
  const tree: TreeContext<R> = {
    idPrefix,
    maxDepth,
    selectedKey,
    isOpen: (node) =>
      choices.get(node.key) ?? (small || selectedWay.has(node.key)),
    setOpen: (key, open) =>
      setChoices((previous) => new Map(previous).set(key, open)),
    nodeName,
    renderNode,
    renderActions,
  }
  return (
    <nav aria-label={label}>
      <ul>
        {built.roots.map((node) => (
          <TreeItem key={node.key} node={node} tree={tree} />
        ))}
      </ul>
    </nav>
  )
}
