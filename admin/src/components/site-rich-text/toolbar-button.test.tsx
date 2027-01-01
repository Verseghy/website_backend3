/**
 * The toolbar's button (`toolbar-button.tsx`) under a toolbar that renders at
 * every key press: it renders again only when something of its look has
 * changed, and a click always runs what the toolbar rendered last.
 * `SiteToolbar.test.tsx` has the same of the whole toolbar on an editor.
 */
import { render, screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { ToolbarButton, type ToolbarButtonProps } from "./toolbar-button"

/** Called at each render of the icon, and so of the button around it. */
const iconRendered = vi.fn()

function Icon() {
  iconRendered()
  return <svg />
}

function OtherIcon() {
  return <svg data-testid="other" />
}

beforeEach(() => {
  iconRendered.mockClear()
})

/**
 * Renders a button, and gives the function that renders it again with other
 * props and everything else made anew, as the toolbar does.
 */
function mountButton(props: Partial<ToolbarButtonProps> = {}) {
  const element = (next: Partial<ToolbarButtonProps>) => (
    <ToolbarButton label="Félkövér" onClick={() => undefined} {...next}>
      {next.children ?? <Icon />}
    </ToolbarButton>
  )
  const { rerender } = render(element(props))
  return (next: Partial<ToolbarButtonProps> = {}) => rerender(element(next))
}

describe("ToolbarButton", () => {
  it("renders once while it looks the same", () => {
    const again = mountButton({ pressed: true, disabled: false })
    expect(iconRendered).toHaveBeenCalledTimes(1)
    again({ pressed: true, disabled: false })
    again({ pressed: true, disabled: false })
    expect(iconRendered).toHaveBeenCalledTimes(1)
  })

  it("shows every change of its look", () => {
    const again = mountButton()
    const shown = () => screen.getByRole("button")
    again({ pressed: true })
    expect(shown()).toHaveAttribute("aria-pressed", "true")
    again({ pressed: false })
    expect(shown()).toHaveAttribute("aria-pressed", "false")
    again()
    expect(shown()).not.toHaveAttribute("aria-pressed")
    again({ disabled: true })
    expect(shown()).toBeDisabled()
    again({ disabled: false, label: "Dőlt" })
    expect(shown()).toBeEnabled()
    expect(shown()).toHaveAccessibleName("Dőlt")
    again({ children: <OtherIcon /> })
    expect(screen.getByTestId("other")).toBeInTheDocument()
    again({ children: <svg data-testid="drawn" /> })
    again({ children: <svg data-testid="drawn anew" /> })
    expect(screen.getByTestId("drawn anew")).toBeInTheDocument()
  })

  it("runs what was rendered last when it is clicked", async () => {
    const [first, last] = [vi.fn(), vi.fn()]
    const again = mountButton({ onClick: first })
    again({ onClick: last })
    await userEvent.click(screen.getByRole("button"))
    expect(first).not.toHaveBeenCalled()
    expect(last).toHaveBeenCalledTimes(1)
  })
})
