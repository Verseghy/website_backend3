/**
 * Every value that the toolbar offers is one that a save stores unchanged
 * (editor.md §4.5, §3.3): each is applied with the command its menu runs,
 * and the stored HTML must carry it as offered and load back byte for byte.
 * A palette that offered a value which the policy refuses would show a
 * colour that the next save drops.
 */
import { afterAll, describe, expect, it } from "vitest"

import { storedHtmlHarness } from "@/test/stored-html"

import { setCellsAttribute } from "./table-commands"
import {
  BULLET_MARKERS,
  CELL_BORDER,
  CELL_FILLS,
  FONT_SIZES,
  HIGHLIGHTS,
  MAX_LIST_START,
  ORDERED_MARKERS,
  TEXT_COLOURS,
} from "./toolbar-values"

const harness = storedHtmlHarness()

afterAll(() => {
  harness.destroy()
})

/**
 * Loads a body, selects its text, runs a command and saves.
 *
 * @param body - the body.
 * @param run - the command.
 * @returns the stored HTML, after checking that it loads back unchanged.
 */
function applied(body: string, run: () => void): string {
  harness.load(body)
  harness.editor.commands.selectAll()
  run()
  const stored = harness.save(harness.editor.state.doc)
  expect(harness.J(stored)).toBe(stored)
  return stored
}

describe("the toolbar's values", () => {
  it.each(TEXT_COLOURS.map(({ value }) => value))(
    "stores the text colour %s as offered",
    (value) => {
      expect(
        applied("<p>a</p>", () => harness.editor.commands.setColor(value))
      ).toBe(`<p><span style="color: ${value}">a</span></p>`)
    }
  )

  it.each(HIGHLIGHTS.map(({ value }) => value))(
    "stores the highlight %s as offered",
    (value) => {
      expect(
        applied("<p>a</p>", () =>
          harness.editor.commands.setBackgroundColor(value)
        )
      ).toBe(`<p><span style="background-color: ${value}">a</span></p>`)
    }
  )

  it.each(FONT_SIZES.filter(({ value }) => value !== ""))(
    "stores the font size $value as offered",
    ({ value, em }) => {
      expect(value).toBe(`${em}em`)
      expect(
        applied("<p>a</p>", () => harness.editor.commands.setFontSize(value))
      ).toBe(`<p><span style="font-size: ${value}">a</span></p>`)
    }
  )

  it("has the normal size as the size without a declaration", () => {
    const normal = FONT_SIZES.find(({ em }) => em === 1)
    expect(normal?.value).toBe("")
    expect(
      applied('<p><span style="font-size: 2em">a</span></p>', () =>
        harness.editor.commands.unsetFontSize()
      )
    ).toBe("<p>a</p>")
  })

  it.each(ORDERED_MARKERS.filter(({ value }) => value !== ""))(
    "stores the numbered list marker $value as offered",
    ({ value }) => {
      const stored = applied("<p>a</p>", () =>
        harness.editor
          .chain()
          .toggleOrderedList()
          .updateAttributes("orderedList", { type: value })
          .run()
      )
      expect(stored).toContain(`<ol type="${value}">`)
    }
  )

  it.each(BULLET_MARKERS.filter(({ value }) => value !== ""))(
    "stores the bullet marker $value as offered",
    ({ value }) => {
      const stored = applied("<p>a</p>", () =>
        harness.editor
          .chain()
          .toggleBulletList()
          .updateAttributes("bulletList", { listStyleType: value })
          .run()
      )
      expect(stored).toContain(`<ul style="list-style-type: ${value}">`)
    }
  )

  it("stores the highest start of a numbered list, and offers the defaults as no attribute", () => {
    const stored = applied("<p>a</p>", () =>
      harness.editor
        .chain()
        .toggleOrderedList()
        .updateAttributes("orderedList", { start: MAX_LIST_START })
        .run()
    )
    expect(stored).toContain(`<ol start="${MAX_LIST_START}">`)
    expect(ORDERED_MARKERS[0]?.value).toBe("")
    expect(BULLET_MARKERS[0]?.value).toBe("")
  })

  it.each(CELL_FILLS.map(({ value }) => value))(
    "stores the cell fill %s as offered",
    (value) => {
      const stored = applied(
        "<table><tbody><tr><td>a</td></tr></tbody></table>",
        () => {
          harness.editor.commands.setTextSelection(3)
          setCellsAttribute(harness.editor, "backgroundColor", value)
        }
      )
      expect(stored).toContain(`<td style="background-color: ${value}">`)
    }
  )

  it("stores the preset border on a cell side", () => {
    const stored = applied(
      "<table><tbody><tr><td>a</td></tr></tbody></table>",
      () => {
        harness.editor.commands.setTextSelection(3)
        setCellsAttribute(harness.editor, "borderTop", CELL_BORDER)
      }
    )
    // The serialiser writes the other sides as `none` beside it.
    expect(stored).toContain(`border-top: ${CELL_BORDER}">a</td>`)
  })

  it("names every value with a key of its own in each menu", () => {
    for (const menu of [
      TEXT_COLOURS,
      HIGHLIGHTS,
      CELL_FILLS,
      FONT_SIZES,
      ORDERED_MARKERS,
      BULLET_MARKERS,
    ]) {
      const values = menu.map(({ value }) => value)
      const labels = menu.map(({ label }) => label)
      expect(new Set(values).size).toBe(values.length)
      expect(new Set(labels).size).toBe(labels.length)
    }
  })
})
