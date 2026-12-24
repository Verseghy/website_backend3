/**
 * The images' numbers (editor.md §7.6, POS-C03): the editor's document and
 * the body that a save sends number the same images and agree on which have
 * no alternative text, over every stored form of the editor's golden bodies
 * (E1), a body with images in table cells and a document with uploads.
 */
import { afterAll, describe, expect, it } from "vitest"

import { editorGoldenFiles } from "@/test/golden-e1"
import { storedHtmlHarness } from "@/test/stored-html"

import { SITE_IMAGE_NODE } from "./image-attributes"
import { altMissingNumbers, numberedImages } from "./image-numbers"

const harness = storedHtmlHarness()

afterAll(() => {
  harness.destroy()
})

/** An image of the library, with the attributes given. */
const image = (attributes = "") =>
  `<p><img src="/storage/uploads/a.jpg"${attributes}></p>`

/** The numbers of a document's images without a text. */
const missingIn = (doc: Parameters<typeof numberedImages>[0]) =>
  numberedImages(doc)
    .filter(({ altMissing }) => altMissing)
    .map(({ number }) => number)

describe("altMissingNumbers", () => {
  it.each<[string, string, readonly number[]]>([
    ["no body", "", []],
    ["text", "<p>Szöveg</p>", []],
    ["images with a text", image(' alt="Az udvar"') + image(' alt="0"'), []],
    [
      "no attribute, an empty and a blank one",
      image() + image(' alt=""') + image(' alt="&nbsp; "'),
      [1, 2, 3],
    ],
    ["one among others", image(' alt="a"') + image() + image(' alt="b"'), [2]],
    [
      "images in table cells, which the server counts too",
      '<table><tbody><tr><td><img src="/storage/uploads/a.jpg"></td><td><img src="/storage/uploads/b.jpg" alt="b"></td></tr></tbody></table><p><img src="/storage/uploads/c.jpg"></p>',
      [1, 3],
    ],
  ])("of %s", (_name, html, numbers) => {
    expect(altMissingNumbers(html)).toEqual(numbers)
  })
})

describe("numberedImages", () => {
  it("gives every image the number that it has in the stored body (E1)", () => {
    let images = 0
    // A copy of the plan: `J` and the plan share one editor.
    for (const [name, html] of [...editorGoldenFiles(harness)]) {
      const doc = harness.load(html)
      const numbered = numberedImages(doc)
      images += numbered.length
      expect(missingIn(doc), name).toEqual(altMissingNumbers(harness.save(doc)))
      expect(
        numbered.map(({ number }) => number),
        name
      ).toEqual(numbered.map((_, index) => index + 1))
      for (const { pos } of numbered) {
        expect(doc.nodeAt(pos)?.type.name, name).toBe(SITE_IMAGE_NODE)
      }
    }
    expect(images).toBeGreaterThan(0)
  })

  it("counts an image that stood in a table cell where the save sends it", () => {
    const doc = harness.load(
      `<table><tbody><tr><td>x<img src="/storage/uploads/a.jpg" alt="a"></td><td>y<img src="/storage/uploads/b.jpg"></td></tr></tbody></table>${image()}`
    )
    expect(missingIn(doc)).toEqual([2, 3])
    expect(altMissingNumbers(harness.save(doc))).toEqual([2, 3])
  })

  it("passes the placeholders of uploads by, which no save sends", () => {
    const { editor } = harness
    harness.load(`<p>a</p>${image()}`)
    for (const uploadState of ["pending", "failed"]) {
      editor.commands.insertContentAt(0, {
        type: SITE_IMAGE_NODE,
        attrs: { src: null, uploadState, localKey: uploadState },
      })
    }
    const { doc } = editor.state
    expect(numberedImages(doc)).toEqual([
      { number: 1, pos: doc.content.size - 1, altMissing: true },
    ])
    expect(altMissingNumbers(harness.save(doc))).toEqual([1])
  })
})
