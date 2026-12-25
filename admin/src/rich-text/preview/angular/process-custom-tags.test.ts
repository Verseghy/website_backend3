/**
 * The live site's step over a body as the preview runs it (editor.md §12.1):
 * that its lines are the site's own, what it changes in a body, that it
 * changes nothing else in the editor's golden bodies, and the bodies that it
 * fails on. What the frame does with a hostile body, which this step lets
 * through, is tested in real browsers (`e2e/body-preview-engines.spec.ts`).
 */
import { createHash } from "node:crypto"
import { readdirSync, readFileSync } from "node:fs"
import { resolve } from "node:path"

import { describe, expect, it } from "vitest"

import { createProcessCustomTags } from "./process-custom-tags"

const ORIGIN = "https://admin.example.com"
const processCustomTags = createProcessCustomTags(new URL(ORIGIN), DOMParser)

/**
 * The elements of a body as the site's `article` gets them.
 *
 * @param html - what the step returned.
 * @returns an element of an inert document, with rules of today's HTML, that
 *   holds it.
 */
function parsed(html: string): HTMLElement {
  const article = document.implementation
    .createHTMLDocument("")
    .createElement("article")
  article.innerHTML = html
  return article
}

describe("the copied lines", () => {
  it("are the site's own, byte for byte", () => {
    // To compare with another commit of website_frontend, in a clone of it:
    //   git show <commit>:<path in the file's header> | sed -n '24,63p' | sha256sum
    // A new commit is copied whole, never edited here (editor.md §12.1).
    const file = readFileSync(
      resolve(import.meta.dirname, "process-custom-tags.ts"),
      "utf8"
    )
    const copied = /^ *\/\/ Copied: begin\.\n([^]*?)^ *\/\/ Copied: end\.$/m
    expect(
      createHash("sha256")
        .update(copied.exec(file)?.[1] ?? "")
        .digest("hex")
    ).toBe("c9ff3ebd7951064d9989c44848f367c4e19862db8cef7abea65258dd723b86c0")
  })
})

describe("images", () => {
  it("move in front of the paragraph that holds them, which stays", () => {
    const [image, emptied, ...rest] = parsed(
      processCustomTags(
        '<p style="text-align: center"><img src="/storage/a.png" alt="A" style="height: auto; max-width: 100%; width: 350px"></p>'
      )
    ).children
    expect(rest).toEqual([])
    expect(emptied?.outerHTML).toBe('<p style="text-align: center"></p>')
    // The stored width is the most that it may have.
    expect(image?.outerHTML).toBe(
      `<img src="${ORIGIN}/storage/a.png" alt="A" style="height: auto; max-width: 350px; width: 100%;">`
    )
  })

  it("without a stored width lose every bound", () => {
    const image = parsed(
      processCustomTags(
        '<p><img src="/storage/a.png" style="max-width: 100%"></p>'
      )
    ).querySelector("img")
    expect(image?.getAttribute("style")).toBe("width: 100%;")
  })

  it.each([
    [
      "in one paragraph keep their order in front of it",
      '<p>x</p><p>a<img src="/1.png">b<img src="/2.png">c</p>',
      ["p x", "img 1", "img 2", "p abc"],
    ],
    [
      "in a link leave the link",
      '<p>x</p><p><a href="/y"><img src="/1.png">y</a></p>',
      ["p x", "p y"],
    ],
    [
      "in a table's cell stand above the table",
      '<p>x</p><table><tbody><tr><td><img src="/1.png">y</td></tr></tbody></table>',
      ["p x", "img 1", "table y"],
    ],
    [
      "straight in the body go to its top",
      '<p>x</p><img src="/1.png"><p>y</p>',
      ["img 1", "p x", "p y"],
    ],
  ])("%s", (_name, stored, expected) => {
    const article = parsed(processCustomTags(stored))
    expect(article.querySelectorAll("img").length).toBeGreaterThan(0)
    expect(article.querySelector("a img, td img")).toBeNull()
    expect(
      [...article.children].map((element) =>
        element.localName === "img"
          ? `img ${/(\d)\.png$/.exec(element.getAttribute("src")!)![1]!}`
          : `${element.localName} ${element.textContent}`
      )
    ).toEqual(expected)
  })

  it.each([
    ["/storage/uploads/a.jpg", `${ORIGIN}/storage/uploads/a.jpg`],
    [
      "https://backend.example.net:8443/storage/a%20b.jpg?v=1",
      `${ORIGIN}/storage/a%20b.jpg?v=1`,
    ],
    ["http://example.net/x.png", `${ORIGIN}/x.png`],
  ])("read %s from the given origin", (src, expected) => {
    // A root-relative address is read against the page that the parser is of,
    // which in the admin has the images' origin.
    expect(
      parsed(processCustomTags(`<p><img src="${src}"></p>`))
        .querySelector("img")
        ?.getAttribute("src")
    ).toBe(expected)
  })
})

describe("the rest of a body", () => {
  it("opens every link in a new tab, and keeps its other attributes", () => {
    expect(
      processCustomTags(
        '<p><a href="/a" target="_self" rel="noopener noreferrer">a</a> <a>b</a></p>'
      )
    ).toBe(
      '<head></head><body><p><a href="/a" target="_blank" rel="noopener noreferrer">a</a> <a target="_blank">b</a></p></body>'
    )
  })

  it("is empty for an empty body", () => {
    expect(processCustomTags("")).toBe("")
  })

  it("is let through as it is, hostile or not", () => {
    // The live site's API sends cleaned bodies only; the preview's frame is
    // made for the others.
    const hostile =
      '<p onclick="x()">a</p><script>x()</script><iframe srcdoc="b"></iframe>'
    expect(processCustomTags(hostile)).toBe(
      `<head></head><body>${hostile}</body>`
    )
  })
})

describe("the editor's golden bodies", () => {
  const folder = resolve(
    import.meta.dirname,
    "../../../../../tests/fixtures/e1"
  )
  const files = readdirSync(folder).filter((name) => name.endsWith(".html"))

  /** An image's declarations, in the order of their names. */
  const declarations = ({ style }: HTMLImageElement) =>
    [...style].sort().map((name) => [name, style.getPropertyValue(name)])

  it("come out with the images moved, the links opened and no other change", () => {
    // Every kind of element that content-v1 allows is in these files. The
    // images are taken out on both sides and compared alone.
    expect(files.length).toBeGreaterThan(150)
    let images = 0
    for (const file of files) {
      const stored = readFileSync(resolve(folder, file), "utf8")
      const shown = parsed(processCustomTags(stored))
      const expected = parsed(stored)
      const expectedImages = [...expected.querySelectorAll("img")]
      const shownImages = [...shown.querySelectorAll("img")]
      expect(shownImages.length, file).toBe(expectedImages.length)
      for (const [index, image] of expectedImages.entries()) {
        images += 1
        const moved = shownImages[index]!
        // content-v1 has an image only alone in a paragraph of the body.
        expect(moved.nextElementSibling?.outerHTML, file).toBe("<p></p>")
        image.style.maxWidth = image.style.width
        image.style.width = "100%"
        expect(declarations(moved), file).toEqual(declarations(image))
        const rest = ({ attributes }: Element) =>
          [...attributes]
            .filter(({ name }) => name !== "style" && name !== "src")
            .map(({ name, value }) => [name, value])
        expect(rest(moved), file).toEqual(rest(image))
      }
      for (const image of [...expectedImages, ...shownImages]) {
        image.remove()
      }
      for (const link of expected.querySelectorAll("a")) {
        link.setAttribute("target", "_blank")
      }
      expect(shown.innerHTML, file).toBe(expected.innerHTML)
    }
    expect(images).toBeGreaterThan(5)
  })
})

describe("a body that the step fails on", () => {
  // The live site then shows no text at all, and the preview says that it
  // could not be made (`BodyPreview.tsx`). The server's sanitiser removes such
  // an image or refuses the body, so only one that is not saved can hold it.
  it.each([
    ["an image without an address", '<p>a</p><p><img alt="x"></p>'],
    ["an address that cannot be read", '<p><img src="http://["></p>'],
    [
      "a name that hides a function of the parsed document",
      '<img src="/a.png" name="getElementsByTagName">',
    ],
  ])("has %s", (_name, stored) => {
    expect(() => processCustomTags(stored)).toThrow()
  })

  it("is none whose image stands straight in the body", () => {
    // `parent2` of the copied lines is then the `<html>` around the body, so
    // no parsed image is without one.
    expect(() => processCustomTags('<img src="/a.png">')).not.toThrow()
  })
})
