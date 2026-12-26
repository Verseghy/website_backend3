/**
 * Shared setup of the unit tests.
 *
 * - Registers the jest-dom matchers (`toBeInTheDocument` …).
 * - Gives `findBy...` and `waitFor` 15 seconds instead of Testing Library's
 *   one, which a slow or loaded machine exceeds while it renders a page. It
 *   must be well over five seconds: for so long React may put off a change of
 *   page, which it renders as a transition, so a wait of five seconds gives up
 *   in the moment in which the page comes (`setup.test.tsx`). The limit is a
 *   guard against a test that hangs: a wait ends as soon as its check passes.
 *   A test that waits until something is gone that also goes by itself, such
 *   as a delete's notice after ten seconds, gives that wait a shorter one.
 * - Unmounts rendered trees after each test. Under jsdom,
 *   `finish-react-tasks.ts` then lets React finish what it had put off.
 * - Forgets the notes of the own saves (`forgetOwnSaves`, ADR 0064) before
 *   each test: they are the page's, and each test is a page of its own,
 *   whose fake API counts its versions from the start again. A note of an
 *   earlier test would base a save on a version of that test. So is the
 *   body that the last save of a post or a page stored (`forgetSavedBodies`),
 *   which a later test's record of the same id and version would show
 *   unread.
 * - Fails any test that writes to `console.error` without expecting it. The
 *   i18n provider reports a missing Hungarian key through `console.error`
 *   (ADR 0021 §3), so a screen that would show English fails its test. React
 *   reports its own runtime warnings the same way.
 *
 * A test that expects an error message replaces `console.error` with
 * `vi.spyOn(console, "error").mockImplementation(...)`; `restoreMocks` undoes it.
 */
import "@testing-library/jest-dom/vitest"
import { cleanup, configure } from "@testing-library/react"
import { afterEach, beforeEach, vi } from "vitest"

import { forgetOwnSaves } from "@/data-provider/stale-save"
import { forgetSavedBodies } from "@/data-provider/saved-bodies"

configure({ asyncUtilTimeout: 15_000 })

// jsdom implements neither matchMedia nor ResizeObserver. The kit's theme
// provider and sidebar call matchMedia, and Base UI popups observe sizes, so
// both get inert stand-ins: no media query matches, nothing is ever resized.
// Files that run in the `node` environment have no `window` at all.
const hasWindow = typeof window !== "undefined"
if (hasWindow && typeof window.matchMedia !== "function") {
  window.matchMedia = (query: string): MediaQueryList => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  })
}
if (hasWindow && typeof window.ResizeObserver !== "function") {
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
}
// jsdom's `scrollTo` only reports "Not implemented" on its virtual console.
// ra-core scrolls to the top when a list changes its page or sort, which
// the list screens' tests do, so it gets an inert stand-in: nothing scrolls.
// A real browser (`vitest.browser.config.ts`) lays out and scrolls, and keeps
// its own functions.
if (hasWindow && navigator.userAgent.includes("jsdom")) {
  window.scrollTo = () => {}
  // jsdom has no `scrollIntoView`, which the history panel calls.
  Element.prototype.scrollIntoView = () => {}
  // jsdom lays nothing out, and its ranges have no boxes at all. A
  // ProseMirror view measures the cursor through a range when a command
  // scrolls it into view (TipTap's `focus()` and `scrollIntoView()`, which
  // the body editor's toolbar runs), so ranges get the empty boxes that
  // jsdom gives elements.
  Range.prototype.getClientRects = function getClientRects(): DOMRectList {
    return document.createElement("span").getClientRects()
  }
  Range.prototype.getBoundingClientRect =
    function getBoundingClientRect(): DOMRect {
      return document.createElement("span").getBoundingClientRect()
    }
}

// jsdom has no object URLs, which the image input shows a chosen file with.
// A `node` file keeps Node's own.
if (hasWindow) {
  URL.createObjectURL = () => "blob:proba"
  URL.revokeObjectURL = () => {}
}

let unexpected: unknown[][] = []

beforeEach(() => {
  forgetOwnSaves()
  forgetSavedBodies()
  unexpected = []
  vi.spyOn(console, "error").mockImplementation((...args: unknown[]) => {
    unexpected.push(args)
  })
})

afterEach(() => {
  if (hasWindow) {
    cleanup()
  }
  // A test that installed its own spy replaced ours, so `unexpected` stays empty.
  const calls = unexpected
  unexpected = []
  if (calls.length > 0) {
    throw new Error(
      `Unexpected console.error during the test:\n${calls.map((args) => args.map(String).join(" ")).join("\n")}`
    )
  }
})
