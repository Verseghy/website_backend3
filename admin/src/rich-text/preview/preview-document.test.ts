/**
 * The preview's document (editor.md §12.2): its own policy stands before
 * everything it covers, the frame's sandbox runs no script, no link has an
 * address or gets one later, each site's stylesheet names no other host, the
 * live site's is the copy that was made, and the body is where the site has
 * it. And a version's document in the history panel (§12.3): the same, without
 * a font and without the address of an embed.
 */
import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import { describe, expect, it } from "vitest"

import { angularRenderers } from "./angular/renderer"
import { frontend2Renderer } from "./frontend2/renderer"
import {
  PREVIEW_CSP,
  PREVIEW_PAGE,
  PREVIEW_SANDBOX,
  previewDocument,
  REVISION_CSP,
  REVISION_SANDBOX,
  revisionDocument,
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

  it.each([
    {
      where: "in a document inside a frame",
      hostile:
        '<iframe title="a" srcdoc="<a href=\'https://example.com/\'>a</a>"></iframe>',
      left: '<iframe title="a"></iframe>',
    },
    {
      // Without the attribute it is an ordinary template, which shows nothing;
      // so it is on the sites, which insert a body with `innerHTML`.
      where: "in a shadow root",
      hostile:
        '<div><template shadowrootmode="open"><a href="https://example.com/">a</a></template></div>',
      left: '<div><template><a href="https://example.com/">a</a></template></div>',
    },
    ...["href", "xlink:href", " HREF "].flatMap((name) =>
      ["set", "animate"].map((animation) => ({
        where: `that a <${animation}> of „${name}” gives`,
        hostile: `<svg><a><${animation} attributeName="${name}" to="https://example.com/"></${animation}><text>a</text></a></svg>`,
        left: "<svg><a><text>a</text></a></svg>",
      }))
    ),
  ])("leaves no address $where", ({ hostile, left }) => {
    const { body } = parsed(previewDocument(PLAIN, hostile, document))
    expect(body.querySelector(PREVIEW_PAGE)?.innerHTML).toBe(left)
  })

  it("leaves the animations that give no address", () => {
    const moving =
      '<svg><rect><animate attributeName="width" to="9"></animate></rect></svg>'
    const { body } = parsed(previewDocument(PLAIN, moving, document))
    expect(body.querySelector(PREVIEW_PAGE)?.innerHTML).toBe(moving)
  })

  it("leaves no address that only a later reading of the page makes a link", () => {
    // A form in a form cannot be written down: each reading of this one's
    // HTML leaves one out, until the `style` stands in the `math`, ends with
    // it, and its text becomes elements.
    const hidden = (forms: number) =>
      `<div><form><math><mtext></form>${"<form></form>".repeat(forms)}<form><mglyph><style></math><a href="https://example.com/">a</a></style></mglyph></form></mtext></math></form></div>`
    const links = (html: string) => parsed(html).links.length
    // The frame reads what two readings before it have written.
    let html = hidden(1)
    const seen = [links(html)]
    for (let reading = 0; reading < 2; reading += 1) {
      html = parsed(html).body.innerHTML
      seen.push(links(html))
    }
    expect(seen).toEqual([0, 0, 1])

    for (const renderer of [PLAIN, angularRenderers.post]) {
      for (const forms of [0, 1, 2]) {
        expect(links(previewDocument(renderer, hidden(forms), document))).toBe(
          0
        )
      }
    }
    // With a next one each time, the body is not shown at all.
    const endless = Array.from({ length: 9 }, (_, forms) => hidden(forms))
    expect(() => previewDocument(PLAIN, endless.join(""), document)).toThrow(
      "still has an address"
    )
  })
})

describe("revisionDocument", () => {
  /** An embed as the server stores it, and one of each other kind. */
  const EMBEDS =
    '<p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/a" width="640" height="360" title="Videó" allow="autoplay" style="width: 100%"></iframe></p>' +
    '<embed src="https://example.com/a"><object data="https://example.com/b"></object>'

  it("allows nothing in its frame, and no frame in its policy", () => {
    expect(REVISION_SANDBOX).toBe("")
    expect(REVISION_CSP).toBe(
      "script-src 'none'; object-src 'none'; frame-src 'none'"
    )
    const { head } = parsed(revisionDocument(PLAIN, "<p>a</p>", document))
    expect(head.children[1]?.outerHTML).toBe(
      `<meta http-equiv="Content-Security-Policy" content="${REVISION_CSP}">`
    )
  })

  it("leaves an embed its place and size, and no address", () => {
    const { body } = parsed(revisionDocument(PLAIN, EMBEDS, document))
    const page = body.querySelector(PREVIEW_PAGE)!
    expect(page.innerHTML).not.toMatch(/https:|src=|data="/)
    const frame = page.querySelector("iframe")
    expect(frame?.getAttribute("width")).toBe("640")
    expect(frame?.getAttribute("height")).toBe("360")
    expect(frame?.getAttribute("style")).toBe("width: 100%")
    // Nothing is left to stop at there.
    expect(page.querySelectorAll("[tabindex='-1']")).toHaveLength(3)
    // The preview keeps them: there the player's page is shown.
    expect(previewDocument(PLAIN, EMBEDS, document)).toContain(
      'src="https://www.youtube-nocookie.com/embed/a"'
    )
  })

  it("is one stop of the Tab key, which the preview is not", () => {
    const stops = (html: string) =>
      [...parsed(html).querySelectorAll("[tabindex='0']")].map(
        ({ localName }) => localName
      )
    expect(stops(revisionDocument(PLAIN, EMBEDS, document))).toEqual(["body"])
    expect(stops(previewDocument(PLAIN, EMBEDS, document))).toEqual([])
  })

  it("leaves no link an address, and shows the images", () => {
    const { body } = parsed(
      revisionDocument(
        frontend2Renderer,
        '<p><a href="https://example.com/">a</a> <img src="/storage/a.png"></p>',
        document
      )
    )
    expect(body.querySelector("a")?.hasAttribute("href")).toBe(false)
    expect(body.querySelector("img")?.getAttribute("src")).toBe(
      `${location.origin}/storage/a.png`
    )
  })

  it("asks for no font, and keeps every other rule of the site", () => {
    const face =
      '@font-face {\n  font-family: "Roboto";\n  src: url(/a.woff2) format("woff2"), url(/a.woff) format("woff");\n  unicode-range: U+0-FF, U+131;\n}'
    const rules = 'p { font-family: "Roboto", sans-serif }'
    const site = { ...PLAIN, styles: `${face}${face}${rules}${face}` }
    const styles = (html: string) =>
      parsed(html).head.querySelector("style")?.textContent
    expect(styles(revisionDocument(site, "", document))).toBe(rules)
    expect(styles(previewDocument(site, "", document))).toBe(site.styles)
  })
})

/**
 * A site's stylesheet without its comments.
 *
 * Read from the disk: Vitest gives an imported stylesheet as "".
 *
 * @param site - the site's directory.
 */
const stylesheet = (site: string) =>
  readFileSync(resolve(import.meta.dirname, site, "site.css"), "utf8").replace(
    /\/\*[^]*?\*\//g,
    ""
  )

/** The files that a stylesheet of {@link stylesheet} imports. */
const imports = (css: string) =>
  [...css.matchAll(/@import "([^"]+)"/g)].map(([, path]) => path)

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
    const css = stylesheet("frontend2")
    expect(css).not.toContain("</")
    expect(css).not.toContain("url(")
    expect(imports(css)).toEqual([
      "@fontsource/roboto/400.css",
      "@fontsource/roboto/700.css",
    ])
  })
})

describe("the renderers of the live site", () => {
  it.each([
    [
      "post",
      "verseghy-posts > .container[_ngcontent-post]",
      "verseghy-information",
    ],
    [
      "page",
      "verseghy-information[_nghost-information] > .content[_ngcontent-information]",
      "verseghy-posts",
    ],
  ] as const)(
    "put the body of a %s, not cleaned, where the site's page of it has it",
    (publicPage, around, other) => {
      const { body } = parsed(
        previewDocument(
          angularRenderers[publicPage],
          '<p onclick="x()">Szöveg <img src="https://backend.example.net/storage/a.png"></p>',
          document
        )
      )
      const article = body.querySelector(
        `${PREVIEW_PAGE} > verseghy-root[_nghost-app] > main > ${around} > verseghy-page-renderer > .content[_ngcontent-renderer] > article[_ngcontent-renderer]`
      )
      // The image reads its file from the admin's own address, the only one
      // that the frame may ask.
      expect(article?.innerHTML).toBe(
        `<img src="${location.origin}/storage/a.png" style="width: 100%;"><p onclick="x()">Szöveg </p>`
      )
      expect(body.querySelector(other)).toBeNull()
    }
  )

  it("have an empty article for an empty body", () => {
    expect(
      parsed(
        previewDocument(angularRenderers.post, "", document)
      ).querySelector("article")?.innerHTML
    ).toBe("")
  })

  it("need the document of a window", () => {
    const inert = document.implementation.createHTMLDocument()
    expect(() => angularRenderers.post.render("<p>x</p>", inert)).toThrow(
      "the document of an open window"
    )
  })

  it("have a stylesheet that stays inside its element and names no host", () => {
    const css = stylesheet("angular")
    expect(css).not.toContain("</")
    expect(css).not.toContain("url(")
    // The light italic is the one that an `em` has on the site.
    expect(imports(css)).toEqual([
      "@fontsource/roboto/300-italic.css",
      "@fontsource/roboto/400.css",
      "@fontsource/roboto/700.css",
    ])
  })

  it("have the site's rules, none of them edited", () => {
    // The rules of `angular/site.css` without its comments and line breaks. A
    // new sum belongs only to a new copy (editor.md §12.1, "When the copy must
    // be updated"). To make one, in a clone of website_frontend: compile the
    // five files that the header names with its version of Sass, scope each
    // component's with `ShadowCss` of its @angular/compiler, write a name for
    // each number of a scope, and leave out what the header says.
    const rules = stylesheet("angular").replace(/\s+/g, " ").trim()
    expect(createHash("sha256").update(rules).digest("hex")).toBe(
      "41595df0223422265abf09965da182308c9953ae3d753d60a23b25c93cc22c4c"
    )
  })

  it("write every scope that their stylesheet asks for", () => {
    // A rule whose attribute no element has would be lost without a word.
    const scopes = (text: string) =>
      [...new Set(text.match(/_ng(?:content|host)-[a-z]+/g) ?? [])].sort()
    expect(
      scopes(
        angularRenderers.post.render("<p>x</p>", document) +
          angularRenderers.page.render("<p>x</p>", document)
      )
    ).toEqual(scopes(stylesheet("angular")))
  })
})
