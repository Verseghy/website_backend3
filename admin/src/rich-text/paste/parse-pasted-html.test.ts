/**
 * The names that shadow DOM properties (editor.md §5.2 step 3). jsdom shadows
 * a document's properties but not a form's, and Chromium the other way round
 * for an inert document, so `npm test` and `npm run test:browser` each check
 * a part that the other cannot.
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { CONTENT_V1_POLICY } from "../policy"
import { embedCodeIframe } from "../youtube-input"
import { normalizePastedHtml } from "./normalize-pasted-html"
import { parsePastedHtml } from "./parse-pasted-html"
import { plainTextFallback } from "./paste-filter"
import { clipboardHtml } from "@/test/paste-arbitrary"

const policy = CONTENT_V1_POLICY
const parser = new DOMParser()

/** A name that is no DOM property; what a test replaces, and what with. */
const HARMLESS = "vfg-nev"
const NAME = "@@"

/** Every property of a form and of a document, in the engine at hand. */
const PROPERTIES = (() => {
  const plain = parser.parseFromString("", "text/html")
  const names = new Set(["constructor", "hasOwnProperty", "toString"])
  for (const object of [plain, plain.createElement("form")]) {
    for (const name in object) {
      names.add(name)
    }
  }
  return [...names]
})()

/** The elements a form or a document answers for, and two that it does not. */
const TAGS = [
  "button",
  "embed",
  "fieldset",
  "form",
  "iframe",
  "img",
  "input",
  "object",
  "output",
  "select",
  "textarea",
  "div",
  "a",
] as const

/** The filter's result for `html` with {@link NAME} replaced by `name`. */
const filtered = (html: string, name: string) =>
  normalizePastedHtml(html.replaceAll(NAME, name), { policy, parser })

describe("parsePastedHtml", () => {
  const attributes = (html: string) =>
    [...parsePastedHtml(html, parser).body.querySelectorAll("*")].map(
      (element) => [element.getAttribute("id"), element.getAttribute("name")]
    )

  it.each([
    "button",
    "embed",
    "fieldset",
    "iframe",
    "img",
    "input",
    "object",
    "output",
    "select",
    "textarea",
  ])("drops a name and an id of %s that shadow a property", (tag) => {
    expect(
      attributes(`<form><${tag} id="children" name="body"></${tag}></form>`)
    ).toEqual([
      [null, null],
      [null, null],
    ])
  })

  it("keeps other names and ids, which the pasted styles may select", () => {
    expect(
      attributes('<img id="hero" name="Children"><p id="title">a</p>')
    ).toEqual([
      ["hero", "Children"],
      ["title", null],
    ])
  })

  it("works when the methods it needs are shadowed themselves", () => {
    const names = [
      "createElement",
      "getAttribute",
      "getElementsByTagName",
      "querySelectorAll",
      "removeAttribute",
    ]
    const html = names
      .map((name) => `<form name="${name}"><input name="${name}"></form>`)
      .join("")
    expect(attributes(html).flat()).toEqual(
      Array.from({ length: names.length * 4 }, () => null)
    )
  })
})

describe("a name that shadows a DOM property changes nothing", () => {
  it("for any property of a form or a document", () => {
    const html = `<p>a</p><form name="${NAME}"><input name="${NAME}"><select id="${NAME}"></select><p style="display: none">x</p><ul><li>b</li></ul><table><tr><td>c<img name="${NAME}" src="a.jpg"></td></tr></table></form><img name="${NAME}"><object id="${NAME}"></object>d`
    const expected = filtered(html, HARMLESS)
    expect(expected.html).toContain("<li>b</li>")
    expect(expected.report.pictures.removed).toBe(3)
    expect(PROPERTIES).toEqual(
      expect.arrayContaining(["body", "children", "childNodes", "localName"])
    )
    for (const name of PROPERTIES) {
      expect(filtered(html, name), name).toEqual(expected)
    }
  })

  it("in any clipboard HTML", () => {
    const named = fc
      .tuple(
        fc.constantFrom(...TAGS),
        fc.constantFrom("id", "name"),
        clipboardHtml
      )
      .map(
        ([tag, attribute, html]) =>
          `<${tag} ${attribute}="${NAME}">${html}</${tag}>`
      )
    const inForm = fc
      .array(fc.oneof(named, clipboardHtml), { maxLength: 4 })
      .map((parts) => `<form>${parts.join("")}</form>`)
    fc.assert(
      fc.property(
        fc.array(fc.oneof(inForm, named), { minLength: 1, maxLength: 3 }),
        fc.constantFrom(...PROPERTIES),
        (parts, name) => {
          const html = parts.join("")
          expect(filtered(html, name)).toEqual(filtered(html, HARMLESS))
        }
      )
    )
  })

  it("in the plain-text fallback and in embed code pasted as text", () => {
    expect(
      plainTextFallback(
        '<img name="body"><form><input name="querySelectorAll"><p>a</p></form>',
        parser
      )
    ).toBe("<p>a</p>")
    expect(
      embedCodeIframe(
        '<iframe name="body" src="https://www.youtube.com/embed/dQw4w9WgXcQ"></iframe>',
        parser
      )?.localName
    ).toBe("iframe")
  })
})
