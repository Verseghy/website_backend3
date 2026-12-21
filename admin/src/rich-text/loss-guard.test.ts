import fc from "fast-check"
import { afterAll, describe, expect, it } from "vitest"

import {
  normaliserOutputs,
  regressionFixtures,
  storedHtmlHarness,
} from "@/test/stored-html"

import {
  factKey,
  factLabel,
  inventoryOf,
  legacyLoss,
  lostFacts,
  type InventoryFact,
} from "./loss-guard"

const harness = storedHtmlHarness()
afterAll(() => harness.destroy())

/** The lost facts of `html` against its canonical form, as labels. */
function lossOf(html: string): string[] {
  return legacyLoss(html, harness.J(html), document).map(
    (fact) => `${factLabel(fact)} ×${fact.count}`
  )
}

/** The count of each fact of `html`, by label. */
function counts(html: string): Record<string, number> {
  return Object.fromEntries(
    [...inventoryOf(html, document).values()].map(({ fact, count }) => [
      factLabel(fact),
      count,
    ])
  )
}

const LOCKED_IMAGE =
  "display: block; height: auto; margin: 0 auto; max-width: 100%"
const TABLE_STYLE = "border-collapse: collapse; max-width: fit-content"
const TBODY_STYLE = "display: table-row-group"

describe("inventoryOf", () => {
  it("counts elements, attributes and style properties as the server's golden test does", () => {
    expect(
      counts(
        '<p style="text-align: center">a <span style="color: #c00000; font-size: 1.25em">b</span></p><p>c</p>'
      )
    ).toEqual({
      "<p>": 2,
      "p[style]": 1,
      "p[style] text-align": 1,
      "<span>": 1,
      "span[style]": 1,
      "span[style] color": 1,
      "span[style] font-size": 1,
    })
  })

  it("parses a fragment in a div of an inert document, where nothing runs", () => {
    const found = counts(
      '<img src="/storage/uploads/a.jpg" onerror="window.__ran = 1"><script>window.__ran = 2</script>'
    )
    expect(found["<img>"]).toBe(1)
    expect(found["img[onerror]"]).toBe(1)
    expect(found["<script>"]).toBe(1)
    // The `div` itself is not counted.
    expect(found["<div>"]).toBeUndefined()
    expect((window as { __ran?: number }).__ran).toBeUndefined()
  })

  it("leaves out what shows nothing: empty tables, rows and marks, and iframes without an address", () => {
    expect(
      counts(
        `<table style="${TABLE_STYLE}"></table><p><a href="/x"></a><strong> </strong></p><p data-youtube-video=""><iframe allow="autoplay"></iframe></p>`
      )
    ).toEqual({ "<p>": 2 })
    // A mark with an image, a rule or a line break shows something.
    expect(counts('<p><a href="/x"><br></a></p>')["<a>"]).toBe(1)
    // An embed with an address keeps its paragraph's marker.
    expect(
      counts(
        '<p data-padlet-embed=""><iframe src="https://padlet.com/embed/k"></iframe></p>'
      )
    ).toMatchObject({ "p[data-padlet-embed]": 1, "<iframe>": 1 })
  })

  it("refuses what is not a body or a document, with what to pass", () => {
    expect(() => inventoryOf(1 as unknown as string, document)).toThrow(
      /must be the body as a string/
    )
    expect(() => inventoryOf("", {} as Document)).toThrow(
      /must be a DOM document/
    )
  })
})

describe("lostFacts", () => {
  /** An inventory of the given facts and counts. */
  function inventory(...facts: [InventoryFact, number][]) {
    return new Map(
      facts.map(([fact, count]) => [factKey(fact), { fact, count }])
    )
  }
  const element = (tag: string): InventoryFact => ({
    kind: "element",
    tag,
    name: null,
  })
  const property = (tag: string, name: string): InventoryFact => ({
    kind: "property",
    tag,
    name,
  })

  it("names each fact the canonical form has fewer of, with how many fewer", () => {
    expect(
      lostFacts(
        inventory([element("img"), 3], [element("hr"), 1]),
        inventory([element("img"), 1], [element("hr"), 1])
      )
    ).toEqual([{ ...element("img"), count: 2 }])
  })

  it("never counts a paragraph or a table span", () => {
    expect(
      lostFacts(
        inventory(
          [element("p"), 4],
          [{ kind: "attribute", tag: "td", name: "colspan" }, 2]
        ),
        inventory([element("p"), 1])
      )
    ).toEqual([])
  })

  it("counts a merged mark or tbody only when none is left", () => {
    const loaded = inventory([element("strong"), 2], [element("tbody"), 2])
    expect(
      lostFacts(
        loaded,
        inventory([element("strong"), 1], [element("tbody"), 1])
      )
    ).toEqual([])
    expect(lostFacts(loaded, inventory([element("tbody"), 1]))).toEqual([
      { ...element("strong"), count: 2 },
    ])
  })

  it("lets a paragraph's alignment move to the cells, and no further", () => {
    const loaded = inventory([property("p", "text-align"), 3])
    expect(
      lostFacts(loaded, inventory([property("td", "text-align"), 3]))
    ).toEqual([])
    expect(
      lostFacts(loaded, inventory([property("th", "text-align"), 1]))
    ).toEqual([{ ...property("p", "text-align"), count: 2 }])
  })

  it("never reports more than the body had, or a fact it did not have", () => {
    const facts = fc.constantFrom(
      element("img"),
      element("strong"),
      element("p"),
      property("p", "text-align"),
      property("td", "text-align"),
      { kind: "attribute", tag: "td", name: "rowspan" } as InventoryFact
    )
    const side = fc.array(fc.tuple(facts, fc.integer({ min: 1, max: 5 })), {
      maxLength: 6,
    })
    fc.assert(
      fc.property(side, side, (loadedFacts, canonicalFacts) => {
        const loaded = inventory(...loadedFacts)
        const canonical = inventory(...canonicalFacts)
        for (const lost of lostFacts(loaded, canonical)) {
          const had = loaded.get(factKey(lost))?.count ?? 0
          expect(lost.count).toBeGreaterThan(0)
          expect(lost.count).toBeLessThanOrEqual(had)
        }
        // A body compared with itself loses nothing.
        expect(lostFacts(loaded, loaded)).toEqual([])
      })
    )
  })
})

describe("legacyLoss over the editor's canonical form", () => {
  it("finds nothing in the editor's own shapes", () => {
    const body = `<h2 style="text-align: center">Eredmények</h2><p>Szöveg <strong>félkövér</strong></p><table style="${TABLE_STYLE}"><tbody style="${TBODY_STYLE}"><tr><td>a</td><td>b</td></tr></tbody></table><p><img src="/storage/uploads/a.jpg" alt="kép" width="350" height="175" style="${LOCKED_IMAGE}; width: 350px"></p>`
    expect(harness.J(body)).toBe(body)
    expect(lossOf(body)).toEqual([])
  })

  it("finds nothing in the sanitiser's outputs of its regression fixtures, which serve_content can serve", () => {
    for (const { name, output } of regressionFixtures()) {
      expect([name, lossOf(output)]).toEqual([name, []])
    }
  })

  it("finds nothing in the import normaliser's outputs", () => {
    for (const { name, html } of normaliserOutputs()) {
      expect([name, lossOf(html)]).toEqual([name, []])
    }
  })

  it("names what the site schema cannot hold: an image of a refused address, a caption, a list's thead", () => {
    expect(lossOf('<p><img src="javascript:alert(1)" alt="x"></p>')).toEqual([
      "<img> ×1",
      "img[src] ×1",
      "img[alt] ×1",
    ])
    expect(
      lossOf(
        `<table style="${TABLE_STYLE}"><caption>Cím</caption><tbody style="${TBODY_STYLE}"><tr><td>a</td></tr></tbody></table>`
      )
    ).toEqual(["<caption> ×1"])
  })

  it("names a style property the schema drops", () => {
    expect(lossOf('<p><span style="font-family: Arial">a</span></p>')).toEqual([
      "<span> ×1",
      "span[style] ×1",
      "span[style] font-family ×1",
    ])
  })

  it("compares nothing for equal bodies", () => {
    expect(legacyLoss("<p>a</p>", "<p>a</p>", {} as Document)).toEqual([])
  })
})

describe("factLabel", () => {
  it("names a fact in the server's spelling", () => {
    expect(factLabel({ kind: "element", tag: "iframe", name: null })).toBe(
      "<iframe>"
    )
    expect(factLabel({ kind: "attribute", tag: "img", name: "title" })).toBe(
      "img[title]"
    )
    expect(factLabel({ kind: "property", tag: "td", name: "padding" })).toBe(
      "td[style] padding"
    )
  })
})
