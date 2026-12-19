/**
 * The line of a menu item's move to another parent (ADR 0098): how each side
 * reads, and the line itself in the Hungarian i18n context. The two screens
 * that show it are tested in `HistoryPanel.test.tsx` and
 * `../activity/ActivityLogList.test.tsx`.
 */
import { screen } from "@testing-library/react"
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"
import { renderHungarian } from "@/test/render"

import { ParentChangeText, parentName } from "./ParentChangeText"

describe("parentName", () => {
  it("names the top level, a parent by its name, and one without a name by its id", () => {
    expect(parentName(null, "felső szint")).toBe("felső szint")
    expect(parentName({ id: 4, name: "Rólunk" }, "felső szint")).toBe(
      "Rólunk"
    )
    expect(parentName({ id: 12, name: null }, "felső szint")).toBe("#12")
  })

  it("keeps a name exactly as the server sent it", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 1, max: Number.MAX_SAFE_INTEGER }),
        fc.string(),
        fc.string(),
        (id, name, topLevel) => {
          expect(parentName({ id, name }, topLevel)).toBe(name)
          expect(parentName({ id, name: null }, topLevel)).toBe(`#${id}`)
          expect(parentName(null, topLevel)).toBe(topLevel)
        }
      )
    )
  })
})

describe("ParentChangeText", () => {
  it("says where the move took the item", () => {
    renderHungarian(
      <p data-testid="line">
        <ParentChangeText
          change={{
            old_parent: { id: 4, name: "Rólunk" },
            new_parent: null,
          }}
        />
      </p>
    )
    expect(screen.getByTestId("line")).toHaveTextContent(
      `Áthelyezve: Rólunk → ${hu.activity.top_level}`
    )
  })

  it("shows a name as text, without reading placeholders or markup in it", () => {
    renderHungarian(
      <p data-testid="line">
        <ParentChangeText
          change={{
            old_parent: { id: 4, name: "%{to} $& <b>Régi</b>" },
            new_parent: { id: 12, name: null },
          }}
        />
      </p>
    )
    const line = screen.getByTestId("line")
    expect(line).toHaveTextContent("Áthelyezve: %{to} $& <b>Régi</b> → #12")
    expect(line.querySelector("b")).toBeNull()
  })

  it("shows nothing for an entry without a parent change", () => {
    renderHungarian(
      <p data-testid="line">
        <ParentChangeText change={null} />
      </p>
    )
    expect(screen.getByTestId("line")).toBeEmptyDOMElement()
  })
})
