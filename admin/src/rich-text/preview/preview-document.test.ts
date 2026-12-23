/**
 * The preview's document (editor.md §12.2): its own policy stands before
 * everything it covers, the frame's sandbox runs no script, no link has an
 * address, the site's stylesheet names no other host, and the body is where
 * the site has it.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import { describe, expect, it } from "vitest"

import { frontend2Renderer } from "./frontend2/renderer"
import {
  PREVIEW_CSP,
  PREVIEW_PAGE,
  PREVIEW_SANDBOX,
  previewDocument,
  type SiteRenderer,
} from "./preview-document"

/** A site that shows a body as it is. */
const PLAIN: SiteRenderer = {
  styles: "p { color: red }",
  render: (stored) => stored,
}

/** The document's text, parsed as the frame parses it. */
const parsed = (html: string) =>
  new DOMParser().parseFromString(html, "text/html")

describe("previewDocument", () => {
  it("sets its policy before its styles and its body", () => {
    const html = previewDocument(PLAIN, "<p>Szöveg</p>", document)
    // editor.md §12.2 gives the policy word for word.
    expect(PREVIEW_CSP).toBe("script-src 'none'; object-src 'none'")
    const { head, body, compatMode } = parsed(html)
    expect(compatMode).toBe("CSS1Compat")
    const [charset, policy, ...rest] = head.children
    expect(charset?.outerHTML).toBe('<meta charset="utf-8">')
    expect(policy?.outerHTML).toBe(
      `<meta http-equiv="Content-Security-Policy" content="${PREVIEW_CSP}">`
    )
    expect(rest.map(({ localName }) => localName)).toEqual(["style", "style"])
    expect(rest[0]?.textContent).toBe(PLAIN.styles)
    expect(body.children).toHaveLength(1)
    expect(body.querySelector(PREVIEW_PAGE)?.innerHTML).toBe("<p>Szöveg</p>")
  })

  it("lets the admin measure the frame, and no script run in it", () => {
    expect(PREVIEW_SANDBOX).toBe("allow-same-origin")
  })

  it("leaves no link an address, whatever the site keeps", () => {
    // The sandbox does not stop a middle click (editor.md §12.2).
    const { body } = parsed(
      previewDocument(
        PLAIN,
        '<p><a href="/pages/b" target="_blank" rel="noopener">b</a> <a id="c">c</a></p>' +
          '<map><area href="https://example.com/"></map>' +
          '<svg><a href="https://example.com/"><text>d</text></a>' +
          '<a xlink:href="https://example.com/"><text>e</text></a></svg>' +
          '<math><mi href="https://example.com/">f</mi></math>' +
          // Neither name hides a function that the step calls.
          '<img name="querySelectorAll"><img name="createElement">',
        document
      )
    )
    const page = body.querySelector(PREVIEW_PAGE)!
    expect(page.querySelector("p")?.innerHTML).toBe(
      '<a target="_blank" rel="noopener" role="link" aria-disabled="true">b</a> <a id="c">c</a>'
    )
    expect(page.querySelectorAll("a, area, mi")).toHaveLength(6)
    expect(page.innerHTML).not.toContain("href")
    expect(page.innerHTML).not.toContain("example.com")
  })
})

describe("the renderer of website_frontend2", () => {
  it("puts the cleaned body into the site's column and content", () => {
    const { body } = parsed(
      previewDocument(
        frontend2Renderer,
        '<p onclick="x()">Szöveg <img src="/storage/a.png"></p>',
        document
      )
    )
    const content = body.querySelector(
      `${PREVIEW_PAGE} > .container > .content > div`
    )
    expect(content?.innerHTML).toBe(
      `<p>Szöveg <img src="${location.origin}/storage/a.png"></p>`
    )
  })

  it("needs the document of a window", () => {
    const inert = document.implementation.createHTMLDocument()
    expect(() => frontend2Renderer.render("<p>x</p>", inert)).toThrow(TypeError)
  })

  it("has a stylesheet that stays inside its element and names no host", () => {
    // Read from the disk: Vitest gives an imported stylesheet as "".
    const css = readFileSync(
      resolve(import.meta.dirname, "frontend2/site.css"),
      "utf8"
    ).replace(/\/\*[^]*?\*\//g, "")
    expect(css).not.toContain("</")
    expect(css).not.toContain("url(")
    expect(
      [...css.matchAll(/@import "([^"]+)"/g)].map(([, path]) => path)
    ).toEqual(["@fontsource/roboto/400.css", "@fontsource/roboto/700.css"])
  })
})
