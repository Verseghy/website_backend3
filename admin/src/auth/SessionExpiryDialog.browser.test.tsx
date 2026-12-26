/**
 * What is open on the page behind the in-place sign-in, under the mouse of
 * real browsers: a press beside the sign-in lands on what the layout and the
 * stylesheets put there, which jsdom does not compute. The rest of the dialog,
 * and the presses inside it, are tested in `SessionExpiryDialog.test.tsx`.
 */
import { act, screen, waitFor } from "@testing-library/react"
import { describe, expect, it } from "vitest"
import { commands, server, userEvent } from "vitest/browser"

import "@/index.css"
import { openPagePopup, PAGE_POPUPS } from "@/test/page-popups"
import { renderHungarian } from "@/test/render"

import { SessionExpiryDialog } from "./SessionExpiryDialog"
import { createSessionExpiry } from "./session-expiry"

/** How long a test may take, in ms: a loaded machine is slow with a mouse. */
const TIMEOUT = 60_000

/**
 * Presses and lets go the mouse at a point of the window.
 *
 * @param x - the point, in CSS pixels.
 * @param y - as `x`.
 */
async function press(x: number, y: number): Promise<void> {
  await commands.mouse("move", x, y)
  await commands.mouse("down")
  await commands.mouse("up")
}

describe("SessionExpiryDialog in a browser", () => {
  it.each(Object.entries(PAGE_POPUPS))(
    "leaves a %s of the page open on a press beside the sign-in",
    { timeout: TIMEOUT },
    async (_kind, popup) => {
      const expiry = createSessionExpiry()
      renderHungarian(
        <>
          <SessionExpiryDialog
            expiry={expiry}
            account={() => undefined}
            resume={async () => "resumed"}
            signOut={async () => undefined}
          />
          {popup}
          {/* Taller than the window, as a long form is. */}
          <div style={{ height: "200vh" }} />
        </>
      )
      // In Chromium the page has a scrollbar that takes room. The dialog leaves
      // that strip empty, and the corners on the right are in it. The page
      // gets its scrollbar back a moment after the test before this one.
      await waitFor(() => {
        const { clientWidth } = document.documentElement
        expect(clientWidth < window.innerWidth).toBe(
          server.browser === "chromium"
        )
      })
      const { button, content } = await openPagePopup((opener) =>
        userEvent.click(opener)
      )
      await userEvent.keyboard("Proba")

      let wait: Promise<string> = Promise.resolve("not started")
      act(() => {
        wait = expiry.waitForSignIn(expiry.round())
      })
      const dialog = screen.getByRole("dialog", {
        name: "Lejárt a munkamenet",
      })
      // Each corner of the window: the dialog covers none of them by its looks.
      const { innerWidth: width, innerHeight: height } = window
      for (const [x, y] of [
        [2, 2],
        [width - 2, 2],
        [2, height - 2],
        [width - 2, height - 2],
      ] as const) {
        const { left, right, top, bottom } = dialog.getBoundingClientRect()
        expect(x > left && x < right && y > top && y < bottom).toBe(false)
        await press(x, y)
        expect(button).toHaveAttribute("aria-expanded", "true")
      }

      await userEvent.click(screen.getByLabelText("Jelszó"))
      await userEvent.keyboard("jelszo{Enter}")
      await expect(wait).resolves.toBe("resumed")
      expect(button).toHaveAttribute("aria-expanded", "true")
      await waitFor(() => {
        expect(content.contains(document.activeElement)).toBe(true)
      })
      // The menu and the select have no input: there the text picks an item.
      for (const input of content.querySelectorAll("input")) {
        expect(input).toHaveValue("Proba")
      }
    }
  )
})
