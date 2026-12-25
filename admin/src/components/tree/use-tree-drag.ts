/**
 * The drag and drop of the generic tree (ADR 0018 §3.4): it follows a drag
 * that starts on a node's handle (`./TreeDragParts.tsx`), says which place
 * the tree marks, opens a closed node that the pointer rests on, and hands
 * the drop on as a parent and an index. What a place means and whether the
 * rules take it is `./tree-drop.ts`'s.
 *
 * The browser's own drag events carry it, through
 * `@atlaskit/pragmatic-drag-and-drop`, which evens out the engines'
 * differences and also ends a drag whose handle has left the page, for which
 * browsers send no `dragend`. It takes no key, adds no role and announces
 * nothing: a move without a mouse is the buttons' (`./MoveButtons.tsx`),
 * and the screen's status line speaks for both.
 *
 * - **One drop target**, the whole tree: the place follows from the
 *   pointer's height alone (`dropPlaceAt`), so no gap or indentation between
 *   the rows interrupts a drag.
 * - **A refused place** is marked, and the browser is told that nothing may
 *   be dropped there (`dropEffect`), so it shows its own „not allowed” cursor
 *   and sends no `drop`. The library has no word for this: it knows only
 *   targets and no targets, and without a target it would not say where the
 *   pointer is. So the tree's own `dragover` listener, which runs after the
 *   library's (that one listens on the window, in the capture phase), says
 *   it.
 * - **An interrupted drag** does nothing: Escape, a drop outside the tree or
 *   outside the window all end it without a place. The browser holds the drag,
 *   not the page, so a window that loses the focus does not end it.
 * - **The tree may change under a drag** (a save, a read when the window
 *   regains the focus, the answer to another move): the place names its row by
 *   key, and what it means is asked of the records of the moment, for the mark
 *   at every render and once more at the drop. A drag whose record or place
 *   has gone does nothing.
 * - **A closed node** opens when the pointer has rested inside it for
 *   {@link OPEN_DELAY_MS} and the drop there would be taken, and stays open,
 *   as if its button had been pressed.
 */
import {
  dropTargetForElements,
  monitorForElements,
  type ElementDragPayload,
} from "@atlaskit/pragmatic-drag-and-drop/adapter/element-adapter"
import { combine } from "@atlaskit/pragmatic-drag-and-drop/utils/combine"
import {
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  type RefObject,
} from "react"

import { dropPlaceAt, planDrop, type DropPlace, type RowBox } from "./tree-drop"
import {
  treeKey,
  type BuiltTree,
  type TreeNode,
  type TreeRecord,
} from "./tree-model"
import type { TreeTarget } from "./tree-moves"

/** How long the pointer rests inside a closed node before it opens, in ms. */
export const OPEN_DELAY_MS = 600

/** What a handle attaches to its drag. */
export interface DraggedNode extends Record<string, unknown> {
  /** The tree that the node belongs to: a drag never leaves its tree. */
  readonly tree: string
  /** The node's key. */
  readonly key: string
}

/** The place that a tree marks during a drag. */
export interface DropMark {
  /** The place, whose row or end shows the mark. */
  readonly place: DropPlace
  /** Whether the rules refuse a drop there. */
  readonly refused: boolean
}

/** Options of {@link useTreeDrag}. */
export interface TreeDragOptions<R extends TreeRecord> {
  /** The tree's own name on the page, which its handles attach. */
  readonly tree: string
  /** The flat records that the tree shows. */
  readonly records: readonly R[]
  /** The same records, nested. */
  readonly built: BuiltTree<R>
  /** The depth cap; `undefined` for any depth. */
  readonly maxDepth: number | undefined
  /**
   * Whether a node with children shows them.
   *
   * @param node - the node.
   */
  readonly isOpen: (node: TreeNode<R>) => boolean
  /**
   * Opens a closed node.
   *
   * @param key - the node's key.
   */
  readonly open: (key: string) => void
  /**
   * Moves a dropped record; without it nothing can be dragged.
   *
   * @param record - the record, as the tree shows it.
   * @param to - its parent and its index among the parent's other children.
   */
  readonly onDrop: ((record: R, to: TreeTarget) => void) | undefined
}

/** What {@link useTreeDrag} gives the tree. */
export interface TreeDrag {
  /** The element that holds every row: the drop target. */
  readonly areaRef: RefObject<HTMLElement | null>
  /** The key of the dragged node, or `null` while nothing is dragged. */
  readonly held: string | null
  /**
   * The marked place; `undefined` while the pointer is over none, and where
   * a drop would leave the record where it is.
   */
  readonly mark: DropMark | undefined
}

/**
 * Whether a drag is one of a tree's own.
 *
 * @param source - what is dragged.
 * @param tree - the tree's name.
 * @returns whether one of the tree's handles started it.
 */
function isOwnDrag(
  source: ElementDragPayload,
  tree: string
): source is ElementDragPayload & { data: DraggedNode } {
  return source.data.tree === tree
}

/**
 * Where the rows of a tree are now, from the top down.
 *
 * @param area - the element that holds the rows, each with its node's key in
 *   `data-tree-row`.
 * @returns the rows on the screen: a closed node's hidden ones have no
 *   height.
 */
function rowBoxes(area: HTMLElement): RowBox[] {
  return [...area.querySelectorAll<HTMLElement>("[data-tree-row]")]
    .map((row) => {
      const { top, height } = row.getBoundingClientRect()
      return { key: row.dataset.treeRow ?? "", top, height }
    })
    .filter(({ height }) => height > 0)
}

/**
 * Follows the drags of a tree's handles, as the module documentation says.
 *
 * @param options - see {@link TreeDragOptions}.
 * @returns what the tree shows of the drag; see {@link TreeDrag}.
 */
export function useTreeDrag<R extends TreeRecord>({
  tree,
  records,
  built,
  maxDepth,
  isOpen,
  open,
  onDrop,
}: TreeDragOptions<R>): TreeDrag {
  const areaRef = useRef<HTMLElement>(null)
  const [held, setHeld] = useState<string | null>(null)
  const [place, setPlace] = useState<DropPlace | null>(null)
  const enabled = onDrop !== undefined

  const placeAt = useEffectEvent((area: HTMLElement, y: number) =>
    dropPlaceAt(rowBoxes(area), y, built, isOpen, maxDepth)
  )
  const refuses = useEffectEvent((area: HTMLElement, y: number) => {
    const under = placeAt(area, y)
    const outcome =
      held === null || under === undefined
        ? undefined
        : planDrop(records, held, under, maxDepth)
    return outcome === undefined || outcome.kind === "refused"
  })
  const drop = useEffectEvent((key: string, at: DropPlace) => {
    // Asked again: the records may have changed since the last mark.
    const outcome = planDrop(records, key, at, maxDepth)
    const record = records.find((each) => treeKey(each.id) === key)
    if (outcome?.kind === "move" && record !== undefined) {
      onDrop?.(record, outcome.to)
    }
  })

  useEffect(() => {
    const area = areaRef.current
    if (!enabled || area === null) {
      return
    }
    // Whether the drag under way is this tree's, for the listener below, which
    // sees every drag over the tree: a file's or a link's is not its business.
    let own = false
    const refuse = (event: DragEvent) => {
      if (own && event.dataTransfer && refuses(area, event.clientY)) {
        event.dataTransfer.dropEffect = "none"
      }
    }
    area.addEventListener("dragover", refuse)
    const stop = combine(
      dropTargetForElements({
        element: area,
        canDrop: ({ source }) => isOwnDrag(source, tree),
        getData: ({ input }) => ({ place: placeAt(area, input.clientY) }),
      }),
      monitorForElements({
        canMonitor: ({ source }) => isOwnDrag(source, tree),
        onDragStart: ({ source }) => {
          own = true
          setHeld(isOwnDrag(source, tree) ? source.data.key : null)
        },
        onDropTargetChange: ({ location }) => setPlace(placeOf(location)),
        onDrag: ({ location }) => setPlace(placeOf(location)),
        onDrop: ({ source, location }) => {
          own = false
          setHeld(null)
          setPlace(null)
          const at = placeOf(location)
          if (at !== null && isOwnDrag(source, tree)) {
            drop(source.data.key, at)
          }
        },
      })
    )
    return () => {
      area.removeEventListener("dragover", refuse)
      stop()
      // An account that lost the permission while it dragged holds nothing.
      setHeld(null)
      setPlace(null)
    }
  }, [enabled, tree])

  const outcome =
    held === null || place === null
      ? undefined
      : planDrop(records, held, place, maxDepth)

  // The closed node that the pointer rests inside, if the drop is not refused.
  const under =
    place?.zone === "inside" &&
    outcome !== undefined &&
    outcome.kind !== "refused"
      ? built.nodes.get(place.key)
      : undefined
  const resting =
    under !== undefined && under.children.length > 0 && !isOpen(under)
      ? under.key
      : null
  const openResting = useEffectEvent(open)
  useEffect(() => {
    if (resting === null) {
      return
    }
    const timer = setTimeout(() => openResting(resting), OPEN_DELAY_MS)
    return () => clearTimeout(timer)
  }, [resting])

  return {
    areaRef,
    held,
    mark:
      place === null || outcome === undefined || outcome.kind === "stay"
        ? undefined
        : { place, refused: outcome.kind === "refused" },
  }
}

/** Where the pointer is, as the library reports it. */
interface DragLocation {
  readonly current: {
    readonly dropTargets: readonly { readonly data: Record<string, unknown> }[]
  }
}

/**
 * The place under the pointer, which the tree's drop target attached.
 *
 * @param location - the drag's location.
 * @returns the place, or `null` outside the tree.
 */
function placeOf({ current }: DragLocation): DropPlace | null {
  const place = current.dropTargets[0]?.data.place
  return (place as DropPlace | undefined) ?? null
}
