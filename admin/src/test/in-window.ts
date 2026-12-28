/**
 * What the browser tests of dialogs and popups in a low window ask about the
 * layout (`src/components/dialog-scroll/dialog-scroll.browser.test.tsx`,
 * `src/resources/pickers.browser.test.tsx`). Only for `*.browser.test.tsx`:
 * jsdom lays nothing out, so every answer would be zero there.
 */
import { expect } from "vitest"

/**
 * Expects an element to stand in the window with its whole height.
 *
 * @param element - the element.
 */
export function expectInWindow(element: Element): void {
  const { top, bottom } = element.getBoundingClientRect()
  expect(top).toBeGreaterThanOrEqual(0)
  expect(bottom).toBeLessThanOrEqual(window.innerHeight)
}

/**
 * What scrolls in an element, itself included.
 *
 * @param element - the element.
 * @returns the elements with a scroll area that hold more than they show, from
 *   the outermost on.
 */
export function scrollAreas(element: HTMLElement): Element[] {
  return [element, ...element.querySelectorAll("*")].filter(
    (one) =>
      ["auto", "scroll"].includes(getComputedStyle(one).overflowY) &&
      // The browser rounds both heights.
      one.scrollHeight > one.clientHeight + 1
  )
}
