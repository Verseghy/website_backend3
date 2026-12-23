/**
 * The „Előnézet” view's own parts (editor.md §12): the frame that runs no
 * script, whatever the body is, the site's two widths, and the lines that
 * stand in the frame's place. The site's look, the frame's height and its
 * scroll position need a layout (`BodyPreview.browser.test.tsx`), and the
 * isolation needs real browsers and the served policy
 * (`e2e/body-preview-engines.spec.ts`).
 */
import { screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { describe, expect, it, vi } from "vitest"

import { hu } from "@/i18n/hu"
import { PREVIEW_CSP } from "@/rich-text/preview/preview-document"
import { renderHungarian } from "@/test/render"

import { BodyPreview } from "./BodyPreview"

const DESKTOP = hu.editor.preview.desktop.replace("%{width}", "1280")
const PHONE = hu.editor.preview.phone.replace("%{width}", "500")

/**
 * Shows the preview of a body.
 *
 * @param html - the body.
 * @param phone - whether it is shown as on a phone.
 * @returns the stub that is told of the other width.
 */
function mountPreview(html: string | undefined, phone = false) {
  const onPhoneChange = vi.fn()
  renderHungarian(
    <BodyPreview
      html={html}
      document={document}
      phone={phone}
      onPhoneChange={onPhoneChange}
    />
  )
  return onPhoneChange
}

/** The preview's frame, if it is there. */
const frame = () =>
  screen.queryByTitle<HTMLIFrameElement>(hu.editor.preview.frame)

describe("BodyPreview", () => {
  it("shows a body in a frame that runs no script and sends no form", () => {
    mountPreview('<p onclick="x()">Hír</p><script>x()</script>')
    // editor.md §12.2: exactly this, and never `allow-scripts`.
    expect(frame()).toHaveAttribute("sandbox", "allow-same-origin")
    expect(frame()).not.toHaveAttribute("src")
    expect(frame()?.srcdoc).toContain(`content="${PREVIEW_CSP}"`)
    expect(frame()?.srcdoc).toContain("<p>Hír</p>")
    // Not one element of the body is in the admin's own page.
    expect(screen.queryByText("Hír")).toBeNull()
  })

  it("says that links and embedded players do nothing in it", () => {
    mountPreview("<p>Hír</p>")
    expect(screen.getByText(hu.editor.preview.inert)).toBeVisible()
  })

  it.each([
    [false, "1280px", DESKTOP, PHONE],
    [true, "500px", PHONE, DESKTOP],
  ])(
    "gives the site a window of the chosen width (phone: %s)",
    async (phone, width, chosen, other) => {
      const onPhoneChange = mountPreview("<p>Hír</p>", phone)
      expect(frame()).toHaveStyle({ width })
      expect(
        screen.getByRole("group", { name: hu.editor.preview.widths })
      ).toBeVisible()
      expect(screen.getByRole("button", { name: chosen })).toHaveAttribute(
        "aria-pressed",
        "true"
      )
      const button = screen.getByRole("button", { name: other })
      expect(button).toHaveAttribute("aria-pressed", "false")
      await userEvent.click(button)
      expect(onPhoneChange).toHaveBeenCalledExactlyOnceWith(!phone)
    }
  )

  it.each([
    ["is still read", undefined, hu.editor.preview.reading],
    ["is empty", " \n", hu.editor.preview.empty],
    [
      "breaks the site's own steps",
      '<p>Hír</p><img name="getElementsByTagName">',
      hu.editor.preview.failed,
    ],
  ])("says so, without a frame, when the body %s", (_state, html, message) => {
    mountPreview(html)
    expect(screen.getByRole("status")).toHaveTextContent(message)
    expect(frame()).toBeNull()
  })
})
