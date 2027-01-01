// @vitest-environment node
/**
 * Tests of the DOM that the editor's thread gets. The environment is
 * Node.js's, so that `dom.ts` has to bring it, as in the program.
 */
import { expect, it, vi } from "vitest"

import "./dom"

it("keeps nothing at the window of a document that something looked through", () => {
  const added = vi.spyOn(EventTarget.prototype, "addEventListener")
  const page = document.implementation.createHTMLDocument("")
  page.body.innerHTML = "<p>a</p>"
  expect(page.querySelector("p")?.textContent).toBe("a")
  expect(added).not.toHaveBeenCalled()
})
