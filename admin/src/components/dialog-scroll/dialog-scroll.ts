/**
 * What a dialog does when it is higher than the window, and a popover when it
 * is higher than its place in the window: the part of
 * `src/components/ui/dialog.tsx` and `popover.tsx` that a stylesheet cannot do.
 *
 * The dialog's content stands in one area that is never higher than the window
 * and scrolls as a whole, the title and the buttons with it. They do not stay
 * in view at its edges: on a phone with its keyboard open about 340 pixels are
 * left, and a title with a long path, or the upload's four buttons, one below
 * the other, take most of that alone. So one rule holds in every dialog and in
 * every window: whatever does not fit can be scrolled to.
 *
 * Four things follow, and no dialog has to think of them:
 *
 * - **No list scrolls inside a dialog that scrolls.** Some dialogs give a long
 *   list a height of its own, in which it scrolls while the title and the
 *   buttons stay. That is the better look as long as the dialog fits. Once it
 *   does not, a finger on a phone would move now the list and now the dialog.
 *   So the area is marked with {@link SCROLLS}, and such a list has the class
 *   `in-data-scrolls:max-h-none` beside its own height, which gives it its
 *   whole length. Whether the dialog would fit without the mark shows only
 *   without it, so the mark is taken away to measure whenever the area has
 *   another size, as after a turn of the phone.
 * - **The dialog opens at its start.** Base UI focuses the first button or
 *   input, and the browser scrolls to it. In a question that is „Mégse”, below
 *   everything that the question is about. So a dialog that does not fit
 *   focuses the area itself, from where the arrow keys scroll and Tab goes on
 *   to that button. An input with `autoFocus` keeps the focus.
 * - **The input in use stays in view** when the window gets lower, as it does
 *   in a browser that makes room for the keyboard of a phone: that comes after
 *   the input got the focus.
 * - **A refusal comes into view.** It may stand at an input or above the form,
 *   far from the button that was pressed.
 *
 * A popover scrolls as a whole too, in its popup itself, and all of this holds
 * for it but the second: its first input has the focus, as ever. In a picker's
 * popup the list gets lower first, so that the search input above it stays in
 * view. Only where that would leave fewer than three entries, as in the middle
 * of a window that a keyboard has made low, the popup is marked and scrolls,
 * and the list has its whole length.
 */
import { useCallback, useRef, type RefCallback } from "react"

/**
 * The attribute of the area of a dialog or a popover that holds more than it
 * shows, even while the lists in it have the heights of their own.
 */
export const SCROLLS = "data-scrolls"

/** The role of a refusal, and of every other message that must be seen. */
const MESSAGE = "[role=alert]"

/** What {@link useDialogScroll} gives the dialog. */
export interface DialogScroll {
  /** The `ref` of the area that holds the dialog's content. */
  readonly area: RefCallback<HTMLElement>
  /**
   * The `initialFocus` of the dialog's popup, unless the dialog has its own.
   *
   * @param openedBy - what opened the dialog, as Base UI names it.
   * @returns the element that gets the focus, or `true` for Base UI's choice,
   *   the first element that can take it.
   */
  readonly initialFocus: (openedBy: string) => HTMLElement | true
}

/**
 * Whether an area holds more than it shows.
 *
 * @param area - the area.
 * @returns `true` when there is something to scroll to. The browser rounds
 *   both heights, so a difference of one pixel is none.
 */
function overflows(area: HTMLElement): boolean {
  return area.scrollHeight > area.clientHeight + 1
}

/**
 * Watches the area of an open dialog or popover. It is a `ref`, the same
 * function at every render: React would end the watch and start it again for a
 * new one.
 *
 * @param area - the area; `null` is for the type only, as React calls what
 *   ends the watch instead.
 * @returns what ends the watch.
 */
export function watchScrollArea(
  area: HTMLElement | null
): (() => void) | undefined {
  if (area === null) {
    return undefined
  }
  const showFocused = () => {
    const focused = area.ownerDocument.activeElement
    if (focused !== area && area.contains(focused)) {
      focused?.scrollIntoView({ block: "nearest" })
    }
  }
  const mark = () => {
    const { scrollTop } = area
    const wasMarked = area.hasAttribute(SCROLLS)
    area.removeAttribute(SCROLLS)
    if (overflows(area)) {
      area.setAttribute(SCROLLS, "")
      if (area.scrollTop !== scrollTop) {
        // The shorter lists moved it, though the browser drew nothing in
        // between. Only then: this ends a scroll that is still going on.
        area.scrollTop = scrollTop
      }
      if (!wasMarked) {
        // The lists above it may have become longer.
        showFocused()
      }
    }
  }
  let height = area.clientHeight
  const measure = () => {
    if (area.clientHeight === height) {
      return
    }
    const isLower = area.clientHeight < height
    height = area.clientHeight
    mark()
    if (isLower && overflows(area)) {
      showFocused()
    }
  }
  // Before the browser draws the area for the first time.
  mark()
  // In the next frame: the mark may change the size again, and a browser that
  // is still telling of the sizes reports that as an error of the page.
  let frame = 0
  const size = new ResizeObserver(() => {
    cancelAnimationFrame(frame)
    frame = requestAnimationFrame(measure)
  })
  size.observe(area)
  // The size alone does not tell of what comes into an area that is already as
  // high as the window lets it be.
  const content = new MutationObserver((changes) => {
    if (!area.hasAttribute(SCROLLS)) {
      mark()
    }
    if (!overflows(area)) {
      return
    }
    for (const { addedNodes } of changes) {
      for (const node of addedNodes) {
        if (node instanceof Element) {
          const message = node.matches(MESSAGE)
            ? node
            : node.querySelector(MESSAGE)
          message?.scrollIntoView({ block: "nearest" })
        }
      }
    }
  })
  content.observe(area, { childList: true, characterData: true, subtree: true })
  return () => {
    cancelAnimationFrame(frame)
    size.disconnect()
    content.disconnect()
  }
}

/**
 * Watches the area of a dialog from each opening to its closing.
 *
 * @returns what the dialog passes to its elements; see {@link DialogScroll}.
 */
export function useDialogScroll(): DialogScroll {
  const current = useRef<HTMLElement>(null)
  // The same function at every render, as {@link watchScrollArea} is.
  const area = useCallback((element: HTMLElement | null) => {
    current.current = element
    return watchScrollArea(element)
  }, [])
  const initialFocus = (openedBy: string) => {
    const element = current.current
    if (openedBy === "touch") {
      // As Base UI does by itself: the popup, so that no keyboard comes up.
      return element?.closest<HTMLElement>("[role=dialog]") ?? true
    }
    return element !== null && overflows(element) ? element : true
  }
  return { area, initialFocus }
}
