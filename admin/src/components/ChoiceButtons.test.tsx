import { render, screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { describe, expect, it, vi } from "vitest"

import { ChoiceButtons } from "./ChoiceButtons"

describe("ChoiceButtons", () => {
  it("presses the chosen button alone and says which one was pressed", async () => {
    const onChoose = vi.fn<(value: boolean) => void>()
    const onSubmit = vi.fn()
    const buttons = (chosen: boolean) => (
      <form onSubmit={onSubmit}>
        <ChoiceButtons
          label="Szélesség"
          choices={[
            { value: false, label: "Asztali" },
            { value: true, label: "Telefon", icon: <svg aria-hidden /> },
          ]}
          chosen={chosen}
          onChoose={onChoose}
        />
      </form>
    )
    const { rerender } = render(buttons(false))
    const pressed = () =>
      screen
        .getAllByRole("button")
        .map((button) => [button.textContent, button.ariaPressed])
    expect(screen.getByRole("group", { name: "Szélesség" })).toBeVisible()
    expect(pressed()).toEqual([
      ["Asztali", "true"],
      ["Telefon", "false"],
    ])

    // The caller holds the choice: a press only reports it.
    await userEvent.click(screen.getByRole("button", { name: "Telefon" }))
    expect(onChoose.mock.calls).toEqual([[true]])
    rerender(buttons(true))
    expect(pressed()).toEqual([
      ["Asztali", "false"],
      ["Telefon", "true"],
    ])
    // The panel stands in an edit form in some places.
    expect(onSubmit).not.toHaveBeenCalled()
  })
})
