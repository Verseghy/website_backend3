/**
 * Two versions of a body in real browsers (editor.md §12.3): how they share
 * the room of the panel, and that each frame keeps its document to itself.
 * Vite's servers send no Content-Security-Policy, so here only the sandbox and
 * the document's own policy are in the way; under the served policy, with
 * images, `e2e/revision-view-engines.spec.ts` looks at them.
 */
import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { CoreAdminContext } from "ra-core"
import { afterEach, beforeEach, describe, expect, it } from "vitest"
import { page } from "vitest/browser"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"

import { RichTextComparison } from "./RichTextComparison"

/** What the scripts of {@link HOSTILE} send to the admin's page. */
const RAN = "a hostile script ran"

/** Runs a script in two ways; the live site's renderer cleans neither. */
const HOSTILE = `<p>Hír</p><script>parent.postMessage("${RAN}", "*")</script><img src="data:," onerror='parent.postMessage("${RAN}", "*")'>`

/** The messages that reached the page during a test. */
let messages: unknown[] = []

/** Notes a message. */
const note = ({ data }: MessageEvent) => {
  messages.push(data)
}

beforeEach(async () => {
  messages = []
  addEventListener("message", note)
  await page.viewport(1400, 900)
})

afterEach(() => removeEventListener("message", note))

/** Whether a script of {@link HOSTILE} ran. */
const hasRun = () => messages.includes(RAN)

/**
 * Shows two versions in a panel of a given width.
 *
 * @param width - the panel's width in px.
 * @param before - the older body.
 * @param after - the newer body.
 */
function showVersions(width: number, before: string, after: string) {
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <section data-testid="panel" className="@container" style={{ width }}>
        <RichTextComparison
          label="Tartalom"
          publicPage="post"
          changed
          before={{ number: 1, value: before, refusal: undefined }}
          after={{ number: 2, value: after, refusal: undefined }}
        />
      </section>
    </CoreAdminContext>
  )
}

/** The two frames, the older version's first. */
const frames = () => screen.getAllByTitle<HTMLIFrameElement>(/^Tartalom, /)

/** Where the two frames stand. */
const places = () => frames().map((frame) => frame.getBoundingClientRect())

/** Presses a button by its text. */
const press = (name: string) =>
  fireEvent.click(screen.getByRole("button", { name }))

describe("the two versions", () => {
  it("stand beside each other as on a phone, equally high", () => {
    showVersions(1100, "<p>Régi</p>", `<p>Új</p>${"<p>sor</p>".repeat(200)}`)
    const [was, is] = places()
    expect(was.top).toBe(is.top)
    expect(was.right).toBeLessThanOrEqual(is.left)
    // The phone's window, however long the text is.
    expect([was.width, is.width]).toEqual([500, 500])
    expect(was.height).toBe(is.height)
    expect(was.height).toBeGreaterThanOrEqual(320)
    expect(was.height).toBeLessThan(900)
  })

  it("get narrower with the panel, and stand below each other in a small one", async () => {
    showVersions(800, "<p>Régi</p>", "<p>Új</p>")
    const panel = screen.getByTestId("panel")
    let [was, is] = places()
    expect(was.top).toBe(is.top)
    expect(was.width).toBeGreaterThan(320)
    expect(was.width).toBeLessThan(400)
    expect(is.right).toBeLessThanOrEqual(panel.getBoundingClientRect().right)
    panel.style.width = "360px"
    await waitFor(() => {
      ;[was, is] = places()
      expect(was.bottom).toBeLessThanOrEqual(is.top)
    })
    expect(panel.scrollWidth).toBe(360)
  })

  it("scroll sideways in their halves as in a desktop window, from the text on", () => {
    showVersions(1100, "<p>Régi</p>", "<p>Új</p>")
    press(hu.editor.preview.desktop.replace("%{width}", "1280"))
    const [was, is] = places()
    expect([was.width, is.width]).toEqual([1280, 1280])
    const panel = screen.getByTestId("panel")
    expect(panel.scrollWidth).toBe(1100)
    for (const frame of frames()) {
      expect(frame.parentElement!.scrollLeft).toBe(280)
    }
  })
})

describe("a version's frame", () => {
  it("runs no script and is closed to the admin, without the served policy too", async () => {
    showVersions(1100, HOSTILE, "<p>Új</p>")
    press(hu.editor.preview.angular)
    const [frame] = frames()
    expect(frame.srcdoc).toContain("onerror")
    const loaded = new Promise((resolve) => {
      frame.addEventListener("load", resolve, { once: true })
    })
    // Loaded again, because it may have been ready before this line.
    frame.srcdoc += " "
    await loaded
    expect(frame.contentDocument).toBeNull()
    expect(hasRun()).toBe(false)

    // The same document does run them once the sandbox and its policy allow it.
    const control = document.createElement("iframe")
    control.setAttribute("sandbox", "allow-scripts")
    control.srcdoc = frame.srcdoc.replace("script-src 'none'; ", "")
    document.body.append(control)
    await waitFor(() => expect(hasRun()).toBe(true))
    control.remove()
  })
})
