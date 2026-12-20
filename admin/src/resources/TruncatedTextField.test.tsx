import { render, screen } from "@testing-library/react"
import { RecordContextProvider } from "ra-core"
import { describe, expect, it } from "vitest"

import { TruncatedText, TruncatedTextField } from "./TruncatedTextField"

/**
 * Renders the field over a record whose `name` is `name`.
 *
 * @param name - the field's value.
 * @returns Testing Library's render result.
 */
function renderName(name: unknown) {
  return render(
    <RecordContextProvider value={{ id: 1, name }}>
      <TruncatedTextField source="name" />
    </RecordContextProvider>
  )
}

describe("TruncatedTextField", () => {
  it("shows a value of 40 characters whole, without a tooltip", () => {
    renderName("a".repeat(40))
    expect(screen.getByText("a".repeat(40))).not.toHaveAttribute("title")
  })

  it("cuts a longer value, whose whole text is the tooltip", () => {
    renderName("a".repeat(41))
    expect(screen.getByText(`${"a".repeat(40)}…`)).toHaveAttribute(
      "title",
      "a".repeat(41)
    )
  })

  it("shows markup as text", () => {
    const { container } = renderName("<b>x</b>")
    expect(screen.getByText("<b>x</b>")).toBeInTheDocument()
    expect(container.querySelector("b")).toBeNull()
  })

  it("shows a number as text, and nothing for an empty value", () => {
    const { container, unmount } = renderName(0)
    expect(container).toHaveTextContent("0")
    unmount()
    expect(renderName(null).container).toBeEmptyDOMElement()
  })
})

describe("TruncatedText", () => {
  it("cuts a text that the screen wrote, as the field cuts a value", () => {
    const { unmount } = render(<TruncatedText text={"ő".repeat(40)} />)
    expect(screen.getByText("ő".repeat(40))).not.toHaveAttribute("title")
    unmount()
    render(<TruncatedText text={`<i>${"ő".repeat(41)}`} />)
    expect(screen.getByText(`<i>${"ő".repeat(37)}…`)).toHaveAttribute(
      "title",
      `<i>${"ő".repeat(41)}`
    )
  })
})
