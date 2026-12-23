/**
 * website_frontend2's sanitizer as the preview runs it (editor.md §12.1):
 * what the site changes in a body, the images' host, the links and the
 * attributes that DOMPurify takes off an embed, that it changes nothing else
 * in the editor's golden bodies, and what it takes out of a hostile one. What the frame does with the rest is tested in real browsers
 * (`e2e/body-preview-engines.spec.ts`).
 */
import { readdirSync, readFileSync } from "node:fs"
import { resolve } from "node:path"

import { describe, expect, it } from "vitest"

import { createSanitizer } from "./sanitize"

const ORIGIN = "https://admin.example.com"
const sanitizer = createSanitizer(window, ORIGIN)

/**
 * The elements of a cleaned body.
 *
 * @param html - what the sanitizer returned.
 * @returns the body of a parsed document that holds it.
 */
const parsed = (html: string) =>
  new DOMParser().parseFromString(html, "text/html").body

describe("the images' host", () => {
  it.each([
    ["/storage/uploads/a.jpg", `${ORIGIN}/storage/uploads/a.jpg`],
    [
      "https://backend.example.net:8443/storage/a%20b.jpg?v=1",
      `${ORIGIN}/storage/a%20b.jpg?v=1`,
    ],
    ["http://localhost:3000/x.png", `${ORIGIN}/x.png`],
  ])("reads %s from the given origin", (src, expected) => {
    const image = parsed(sanitizer(`<p><img src="${src}"></p>`))
    expect(image.querySelector("img")?.getAttribute("src")).toBe(expected)
  })

  it("keeps the port of the origin", () => {
    const local = createSanitizer(window, "http://localhost:5150")
    expect(local('<img src="https://example.net/a.png">')).toBe(
      '<img src="http://localhost:5150/a.png">'
    )
  })

  it("leaves an address that cannot be read as it is, and goes on", () => {
    expect(sanitizer('<img src="http://["><img src="/storage/a.png">')).toBe(
      `<img src="http://["><img src="${ORIGIN}/storage/a.png">`
    )
  })

  it("refuses an origin that is no address", () => {
    expect(() => createSanitizer(window, "admin")).toThrow(TypeError)
  })
})

describe("links and embeds", () => {
  it("opens every link in a new tab, on every call", () => {
    const stored =
      '<p><a href="https://example.com/" target="_self" rel="noopener noreferrer">a</a> <a href="/pages/b">b</a></p>'
    const first = sanitizer(stored)
    expect(sanitizer(stored)).toBe(first)
    const links = [...parsed(first).querySelectorAll("a")]
    expect(links).toHaveLength(2)
    for (const link of links) {
      expect(link.target).toBe("_blank")
      expect(link.rel).toBe("noopener")
    }
  })

  it("keeps an embed without the attributes that the site drops", () => {
    // editor.md §11.4: DOMPurify takes them off, so the site plays no video
    // in full screen; the preview shows the same markup.
    const [frame] = parsed(
      sanitizer(
        '<p><iframe src="https://www.youtube-nocookie.com/embed/abcdefghijk" title="Videó" width="700" height="394" allow="fullscreen" allowfullscreen referrerpolicy="strict-origin" style="width: 100%"></iframe></p>'
      )
    ).querySelectorAll("iframe")
    expect(frame?.getAttributeNames().sort()).toEqual([
      "height",
      "src",
      "style",
      "title",
      "width",
    ])
  })

  it("keeps the styles, the list types and the sizes that a body stores", () => {
    const stored =
      '<ol type="a" start="3"><li>x</li></ol>' +
      '<table style="max-width: fit-content"><tbody style="display: table-row-group"><tr><td colspan="2" style="width: 64px">y</td></tr></tbody></table>'
    expect(sanitizer(stored)).toBe(stored)
  })
})

describe("the editor's golden bodies", () => {
  const folder = resolve(
    import.meta.dirname,
    "../../../../../tests/fixtures/e1"
  )
  const files = readdirSync(folder).filter((name) => name.endsWith(".html"))

  it("come out with the site's few changes and no other", () => {
    // The site has DOMPurify 3.4.14 and the preview a newer one (editor.md
    // §12.1, "As built"). This is what makes them the same for content-v1, and
    // what a later version has to pass.
    expect(files.length).toBeGreaterThan(150)
    for (const file of files) {
      const stored = readFileSync(resolve(folder, file), "utf8")
      const expected = parsed(stored)
      for (const link of expected.querySelectorAll("a")) {
        link.setAttribute("target", "_blank")
        link.setAttribute("rel", "noopener")
      }
      for (const image of expected.querySelectorAll("img[src]")) {
        image.setAttribute(
          "src",
          new URL(image.getAttribute("src")!, ORIGIN).href
        )
      }
      for (const embed of expected.querySelectorAll("iframe")) {
        embed.removeAttribute("allow")
        embed.removeAttribute("allowfullscreen")
        embed.removeAttribute("referrerpolicy")
      }
      expect(parsed(sanitizer(stored)).isEqualNode(expected), file).toBe(true)
    }
  })
})

describe("a hostile body", () => {
  it.each([
    ["a script", "<script>parent.x = 1</script>"],
    ["an event handler", '<img src="/a.png" onerror="parent.x = 1">'],
    ["a script's address", '<a href="javascript:parent.x = 1">a</a>'],
    [
      "a frame with a script",
      '<iframe src="javascript:parent.x = 1"></iframe>',
    ],
    [
      "a frame with a document",
      '<iframe srcdoc="<script>1</script>"></iframe>',
    ],
    ["an object", '<object data="/a.svg"></object><embed src="/a.svg">'],
    [
      "a policy or a jump of its own",
      '<meta http-equiv="refresh" content="0">',
    ],
    ["another base address", '<base href="https://example.net/">'],
    ["a stylesheet's link", '<link rel="stylesheet" href="/a.css">'],
    ["a script in a drawing", "<svg><script>parent.x = 1</script></svg>"],
  ])("loses %s", (_name, hostile) => {
    const clean = parsed(sanitizer(`<p>előtte</p>${hostile}<p>utána</p>`))
    expect(clean.firstChild?.textContent).toBe("előtte")
    expect(clean.lastChild?.textContent).toBe("utána")
    expect(
      clean.querySelector("script, object, embed, meta, base, link")
    ).toBeNull()
    for (const element of clean.querySelectorAll("*")) {
      for (const { name, value } of element.attributes) {
        expect(name).not.toMatch(/^on|^srcdoc$/)
        expect(value).not.toMatch(/javascript:/i)
      }
    }
  })
})
