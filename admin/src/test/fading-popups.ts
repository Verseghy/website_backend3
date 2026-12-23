/**
 * Popups that fade out, for the tests of what an editor presses meanwhile.
 *
 * jsdom runs no animation, so Base UI takes a closed popup away at once, and
 * a test would pass that a browser fails: there the popup stays on the page,
 * with the focus in it, for the first moments after it closed.
 */
import { onTestFinished } from "vitest"

/**
 * Lets every popup of the running test fade out without an end: a closed
 * popup stays on the page, as it is in a browser right after it closed. The
 * test's end puts jsdom back as it was.
 */
export function fadePopupsForever(): void {
  const { prototype } = Element
  const original = Object.getOwnPropertyDescriptor(prototype, "getAnimations")
  Object.defineProperty(prototype, "getAnimations", {
    configurable: true,
    value: () => [
      { finished: new Promise<never>(() => undefined), effect: null },
    ],
  })
  onTestFinished(() => {
    if (original === undefined) {
      Reflect.deleteProperty(prototype, "getAnimations")
    } else {
      Object.defineProperty(prototype, "getAnimations", original)
    }
  })
}
