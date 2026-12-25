/**
 * What a tree shows for its drag and drop (ADR 0018 §3.4): the handle at the
 * start of a row, which a drag starts on, and the mark of the place that a
 * drop would name. `./use-tree-drag.ts` follows the drag.
 *
 * Why a handle, and not the whole row: the row holds a link, whose own drag
 * (onto the tab bar, say) and whose „open in a new tab” stay the browser's,
 * and text that can be selected, which no browser allows everywhere inside a
 * draggable element.
 *
 * Why no button: the handle does nothing for the keyboard or a screen reader,
 * which move a node with „Fel”, „Le”, „Beljebb” and „Kijjebb”
 * (`./MoveButtons.tsx`), so it takes no focus and is hidden from the
 * accessibility tree. It is not shown either where the main pointer is a
 * finger (`pointer: coarse`): there the browser starts a drag only after a
 * long press, if at all, and the buttons are the way to move a node. So no
 * touch on the tree ever does anything but scroll and press.
 */
import { draggable } from "@atlaskit/pragmatic-drag-and-drop/adapter/element-adapter"
import { Ban, GripVertical } from "lucide-react"
import { useEffect, useRef } from "react"

import { useT } from "@/i18n/keys"
import { cn } from "@/lib/utils"

import type { DropPlace } from "./tree-drop"
import type { DraggedNode } from "./use-tree-drag"

/**
 * The handle that drags a node with everything under it.
 *
 * @param props.tree - the tree's name, as `useTreeDrag` got it.
 * @param props.nodeKey - the node's key.
 * @param props.name - the node's name, for the tooltip.
 * @returns the handle.
 */
export function DragHandle({
  tree,
  nodeKey,
  name,
}: {
  readonly tree: string
  readonly nodeKey: string
  readonly name: string
}) {
  const t = useT()
  const ref = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    const element = ref.current
    if (element === null) {
      return
    }
    return draggable({
      element,
      getInitialData: (): DraggedNode => ({ tree, key: nodeKey }),
      // The whole row follows the pointer, held where it was grabbed; by
      // default it would be the handle alone.
      onGenerateDragPreview: ({ location, nativeSetDragImage }) => {
        const row = element.closest("[data-tree-row]")
        if (row !== null) {
          const { left, top } = row.getBoundingClientRect()
          const { clientX, clientY } = location.initial.input
          nativeSetDragImage?.(row, clientX - left, clientY - top)
        }
      },
    })
  }, [tree, nodeKey])
  return (
    <span
      ref={ref}
      aria-hidden
      title={t("tree.drag_help", { name })}
      className="flex h-8 w-6 shrink-0 cursor-grab items-center justify-center text-muted-foreground select-none hover:text-foreground pointer-coarse:hidden"
    >
      <GripVertical className="size-4" />
    </span>
  )
}

/**
 * The mark of a place: a line above or below a row for „before” and „after”,
 * and below the last row for `end`, or a frame around the row for „inside”.
 * A refused place has another colour, a dashed line and the sign of a ban, so
 * that the colour is not alone in saying it.
 *
 * @param props.zone - the place's zone in the element that holds the mark,
 *   which is positioned.
 * @param props.refused - whether the rules refuse a drop there.
 * @returns the mark, which takes no pointer.
 */
export function DropMarkLine({
  zone,
  refused,
}: {
  readonly zone: DropPlace["zone"]
  readonly refused: boolean
}) {
  return (
    <span
      aria-hidden
      data-drop-mark={zone}
      data-drop-refused={refused}
      className={cn(
        "pointer-events-none absolute inset-x-0 z-10 flex items-center justify-end",
        refused
          ? "border-dashed border-destructive text-destructive"
          : "border-primary",
        zone === "inside" && "inset-y-0 rounded-md border-2",
        zone === "after" && "-bottom-px h-0 border-t-2",
        (zone === "before" || zone === "end") && "-top-px h-0 border-t-2"
      )}
    >
      {refused ? <Ban className="size-4 rounded-full bg-background" /> : null}
    </span>
  )
}
