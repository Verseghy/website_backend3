/**
 * The „Előnézet” view's own parts (editor.md §12): the frame that runs no
 * script, whatever the body is, the two sites and their two widths, and the
 * lines that stand in the frame's place. The sites' look, the frame's height
 * and its scroll position need a layout (`BodyPreview.browser.test.tsx`), and
 * the isolation needs real browsers and the served policy
 * (`e2e/body-preview-engines.spec.ts`).
 */
import { cleanup, screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { describe, expect, it, vi } from "vitest"

import { hu } from "@/i18n/hu"
import {
  PREVIEW_CSP,
  type PublicPage,
} from "@/rich-text/preview/preview-document"
import { renderHungarian } from "@/test/render"

import { BodyPreview } from "./BodyPreview"
import type { PreviewSite } from "./preview-sites"

const DESKTOP = hu.editor.preview.desktop.replace("%{width}", "1280")
const PHONE = hu.editor.preview.phone.replace("%{width}", "500")

/** Both sites, the default first. */
const SITES = ["frontend2", "angular"] as const

/**
 * Shows the preview of a body.
 *
 * @param html - the body.
 * @param options - `phone`: whether it is shown as on a phone; `site`: the
 *   site that shows it; `publicPage`: what the body belongs to.
 * @returns the stubs that are told of the other width and of the other site.
 */
function mountPreview(
  html: string | undefined,
  {
    phone = false,
    site = "frontend2",
    publicPage = "post",
  }: { phone?: boolean; site?: PreviewSite; publicPage?: PublicPage } = {}
) {
  const onPhoneChange = vi.fn()
  const onSiteChange = vi.fn()
  renderHungarian(
    <BodyPreview
      html={html}
      document={document}
      publicPage={publicPage}
      site={site}
      onSiteChange={onSiteChange}
      phone={phone}
      onPhoneChange={onPhoneChange}
    />
  )
  return { onPhoneChange, onSiteChange }
}

/**
 * The preview's frame, if it is there.
 *
 * @param site - the site that its name says.
 */
const frame = (site: PreviewSite = "frontend2") =>
  screen.queryByTitle<HTMLIFrameElement>(
    hu.editor.preview.frame.replace("%{site}", hu.editor.preview[site])
  )

describe("BodyPreview", () => {
  it.each([
    ["frontend2", "<p>Hír</p>"],
    // Its renderer has no cleaning step: only the frame is in the script's way.
    ["angular", '<p onclick="x()">Hír</p><script>x()</script>'],
  ] as const)(
    "shows a body in a frame that runs no script and sends no form (%s)",
    (site, shown) => {
      mountPreview('<p onclick="x()">Hír</p><script>x()</script>', { site })
      // editor.md §12.2: exactly this, and never `allow-scripts`.
      expect(frame(site)).toHaveAttribute("sandbox", "allow-same-origin")
      expect(frame(site)).not.toHaveAttribute("src")
      expect(frame(site)?.srcdoc).toContain(`content="${PREVIEW_CSP}"`)
      expect(frame(site)?.srcdoc).toContain(shown)
      // Not one element of the body is in the admin's own page.
      expect(screen.queryByText("Hír")).toBeNull()
    }
  )

  it.each([
    ["frontend2", "angular"],
    ["angular", "frontend2"],
  ] as const)(
    "names the shown site, %s, and offers the other, by the keyboard too",
    async (site, other) => {
      const { onSiteChange, onPhoneChange } = mountPreview("<p>Hír</p>", {
        site,
      })
      expect(frame(site)).toBeVisible()
      expect(frame(other)).toBeNull()
      const group = within(
        screen.getByRole("group", { name: hu.editor.preview.sites })
      )
      expect(group.getAllByRole("button")).toHaveLength(2)
      expect(
        group.getByRole("button", { name: hu.editor.preview[site] })
      ).toHaveAttribute("aria-pressed", "true")
      const button = group.getByRole("button", {
        name: hu.editor.preview[other],
      })
      expect(button).toHaveAttribute("aria-pressed", "false")
      await userEvent.click(button)
      button.focus()
      await userEvent.keyboard("{Enter}")
      expect(onSiteChange.mock.calls).toEqual([[other], [other]])
      expect(onPhoneChange).not.toHaveBeenCalled()
    }
  )

  it.each([
    ["post", "verseghy-posts"],
    ["page", "verseghy-information"],
  ] as const)(
    "puts the body of a %s on the live site's page of it",
    (publicPage, around) => {
      mountPreview("<p>Hír</p>", { site: "angular", publicPage })
      expect(
        new DOMParser()
          .parseFromString(frame("angular")!.srcdoc, "text/html")
          .querySelector("article")
          ?.closest("verseghy-posts, verseghy-information")?.localName
      ).toBe(around)
    }
  )

  it("says that links and embedded players do nothing in it", () => {
    mountPreview("<p>Hír</p>")
    expect(screen.getByText(hu.editor.preview.inert)).toBeVisible()
  })

  it.each(
    SITES.flatMap(
      (site) =>
        [
          [site, false, "1280px", DESKTOP, PHONE],
          [site, true, "500px", PHONE, DESKTOP],
        ] as const
    )
  )(
    "gives the site a window of the chosen width (%s, phone: %s)",
    async (site, phone, width, chosen, other) => {
      const { onPhoneChange, onSiteChange } = mountPreview("<p>Hír</p>", {
        site,
        phone,
      })
      expect(frame(site)).toHaveStyle({ width })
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
      expect(onSiteChange).not.toHaveBeenCalled()
    }
  )

  it.each(
    SITES.flatMap(
      (site) =>
        [
          [site, "is still read", undefined, hu.editor.preview.reading],
          [site, "is empty", " \n", hu.editor.preview.empty],
          [
            site,
            "breaks the site's own steps",
            '<p>Hír</p><img name="getElementsByTagName">',
            hu.editor.preview.failed,
          ],
        ] as const
    )
  )(
    "says so, without a frame, when on %s the body %s",
    (site, _state, html, message) => {
      mountPreview(html, { site })
      expect(screen.getByRole("status")).toHaveTextContent(message)
      expect(frame(site)).toBeNull()
      // The way back to the other site stays.
      expect(
        screen.getByRole("group", { name: hu.editor.preview.sites })
      ).toBeVisible()
    }
  )

  it("shows on the one site what breaks the steps of the other", () => {
    // An image without an address, which only a body that is not saved can
    // hold: the live site shows nothing of it, the coming one the rest.
    const html = '<p>Hír</p><p><img alt="Kép"></p>'
    mountPreview(html, { site: "angular" })
    expect(screen.getByRole("status")).toHaveTextContent(
      hu.editor.preview.failed
    )
    cleanup()
    mountPreview(html)
    expect(frame()?.srcdoc).toContain("<p>Hír</p>")
  })
})
