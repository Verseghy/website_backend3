/**
 * The notice of a save over a newer version (ADR 0064) on its own: its
 * Hungarian text, its focus, and its two buttons. What the buttons do on an
 * edit page is tested with the forms (`labels/LabelForm.test.tsx`) and on
 * „Fiókom” (`auth/AccountPage.test.tsx`).
 */
import { screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { describe, expect, it, vi } from "vitest"

import { hu } from "@/i18n/hu"
import { renderHungarian } from "@/test/render"

import { StaleSaveAlert } from "./StaleSaveAlert"

const { message, load, overwrite } = hu.app.form.stale_save

/**
 * Renders the notice with spies for its buttons.
 *
 * @param pending - whether one of the two is under way.
 * @returns the two spies.
 */
function renderAlert(pending = false) {
  const onLoad = vi.fn()
  const onOverwrite = vi.fn()
  renderHungarian(
    <StaleSaveAlert
      onLoad={onLoad}
      onOverwrite={onOverwrite}
      pending={pending}
    />
  )
  return { onLoad, onOverwrite }
}

describe("StaleSaveAlert", () => {
  it("says why nothing was saved and what the buttons do, and takes the focus", () => {
    renderAlert()
    const notice = screen.getByRole("alert")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(notice).toHaveTextContent(message)
    expect(notice).toHaveFocus()
    // The message names both buttons by their labels.
    expect(message).toContain(`„${load}”`)
    expect(message).toContain(`„${overwrite}”`)
  })

  it("calls the page's load and overwrite, each once", async () => {
    const { onLoad, onOverwrite } = renderAlert()
    await userEvent.click(screen.getByRole("button", { name: load }))
    expect(onLoad).toHaveBeenCalledOnce()
    expect(onOverwrite).not.toHaveBeenCalled()
    await userEvent.click(screen.getByRole("button", { name: overwrite }))
    expect(onOverwrite).toHaveBeenCalledOnce()
  })

  it("lets neither button be pressed while one of them is under way", async () => {
    const { onLoad, onOverwrite } = renderAlert(true)
    for (const name of [load, overwrite]) {
      const button = screen.getByRole("button", { name })
      expect(button).toBeDisabled()
      await userEvent.click(button)
    }
    expect(onLoad).not.toHaveBeenCalled()
    expect(onOverwrite).not.toHaveBeenCalled()
  })
})
