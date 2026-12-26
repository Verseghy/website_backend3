/**
 * The editing surface in real browsers (editor.md §11, §13.5, "Editor-surface
 * assertions"): the body editor with the admin's real stylesheets, whose
 * cascade and layout jsdom does not compute. In Chromium, Firefox and WebKit,
 * the content looks as website_frontend2 shows it, its lines break where those
 * of the stored body break outside the editor, the chrome of a node view looks
 * as the admin's, and none of it depends on the admin's theme. The preview
 * (§12.1), which has the site's own stylesheet in a document of its own, looks
 * the same and breaks its lines at the same places.
 */
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react"
import type { TiptapEditorHTMLElement } from "@tiptap/core"
import { CoreAdminContext, Form, ResourceContextProvider } from "ra-core"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { page } from "vitest/browser"

import { SidebarProvider } from "@/components/ui/sidebar"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"

import { SiteRichTextInput } from "./SiteRichTextInput"

const LONG = "Ez egy hosszú szöveg, amely sorokba törne, ha törhetne. ".repeat(
  6
)
const TABLE = '<table style="max-width: fit-content">'
const TBODY = '<tbody style="display: table-row-group">'
const IMAGE_STYLE =
  "display: block; height: auto; margin: 0 auto; max-width: 100%"
const IMAGE = `<p><img src="/storage/uploads/a.jpg" width="350" height="175" style="${IMAGE_STYLE}; width: 350px"></p>`

/**
 * Shows a stored body in the body editor of a post form, saved with `save()`.
 *
 * @param stored - the body.
 * @returns the content's element, the editor's own, and the save's stub.
 */
async function showBody(stored: string) {
  const onSubmit = vi.fn()
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <SidebarProvider>
        {/* The layout's column and the form's width on the wide tab. */}
        <div className="flex w-full max-w-full flex-col">
          <ResourceContextProvider value="posts">
            <Form record={{ id: 7 }} onSubmit={onSubmit} className="max-w-248">
              <SiteRichTextInput
                source="content"
                label="resources.posts.fields.content"
                publicPage="post"
                stored={stored}
              />
              <button type="submit">{hu.ra.action.save}</button>
            </Form>
          </ResourceContextProvider>
        </div>
      </SidebarProvider>
    </CoreAdminContext>
  )
  const content = await screen.findByRole("textbox", {
    name: hu.resources.posts.fields.content,
  })
  // The body is loaded after the editor's first render.
  await waitFor(() => {
    expect(content.childElementCount).toBeGreaterThan(0)
    expect(content.querySelector(".is-editor-empty")).toBeNull()
  })
  return { content, onSubmit }
}

/** The elements that {@link showStored} added, which no render cleans up. */
const storedElements: HTMLElement[] = []

/**
 * Shows a stored body without the editor, as the site has it: its HTML in an
 * element of the stylesheet's class.
 *
 * @param stored - the body.
 * @param width - the element's width in px.
 * @param viewport - the sizes it has.
 * @returns the element.
 */
function showStored(
  stored: string,
  width = 960,
  viewport: "desktop" | "phone" = "desktop"
): HTMLElement {
  const element = document.createElement("div")
  element.className = "vfg-content"
  element.dataset.vfgViewport = viewport
  element.style.width = `${width}px`
  element.innerHTML = stored
  document.body.append(element)
  storedElements.push(element)
  return element
}

/**
 * Opens „Előnézet” over the shown body.
 *
 * @returns the element of the frame's document that holds the body.
 */
async function openPreview(): Promise<HTMLElement> {
  fireEvent.click(screen.getByRole("tab", { name: hu.editor.preview.preview }))
  const frame = await screen.findByTitle<HTMLIFrameElement>(
    hu.editor.preview.frame.replace("%{site}", hu.editor.preview.frontend2)
  )
  return waitFor(() => {
    const body =
      frame.contentDocument?.querySelector<HTMLElement>(".content > div")
    expect(body).toBeTruthy()
    return body!
  })
}

/**
 * Loads the site's two faces of Roboto, with the Hungarian letters.
 *
 * @param target - the document whose text is measured next.
 */
const loadRoboto = (target: Document) =>
  Promise.all(
    ["400", "700"].map((weight) =>
      target.fonts.load(`${weight} 18px "Roboto"`, "árvíztűrő")
    )
  )

/**
 * Waits until the preview's frame is as high as its page. Until then Chromium
 * shows a scrollbar in the frame, which takes room from a phone's column, so
 * the lines end at other words.
 *
 * @param preview - an element of the frame's document, whose fonts are loaded:
 *   they change the height of the page.
 */
const withoutScrollbar = (preview: HTMLElement) =>
  waitFor(() => {
    const { documentElement: root, defaultView: view } = preview.ownerDocument
    expect(root.clientWidth).toBe(view!.innerWidth)
  })

/**
 * The editor of a shown body, for a selection that has no other way in.
 *
 * @param content - the content's element.
 * @returns the editor.
 */
function editorOf(content: HTMLElement) {
  return (content as TiptapEditorHTMLElement).editor!
}

/**
 * The one element of the content that a selector finds.
 *
 * @param content - the content's element.
 * @param selector - the selector.
 * @returns the element.
 */
function only(content: HTMLElement, selector: string): HTMLElement {
  const found = content.querySelectorAll<HTMLElement>(selector)
  expect(found, selector).toHaveLength(1)
  return found[0]!
}

/**
 * How many lines an element's text takes.
 *
 * @param element - the element, whose text has one font size.
 * @returns the number of different line tops.
 */
function lines(element: HTMLElement): number {
  const range = document.createRange()
  range.selectNodeContents(element)
  const tops = [...range.getClientRects()].map((rect) => Math.round(rect.top))
  return new Set(tops).size
}

/**
 * The words of each line of an element's text, block by block.
 *
 * @param root - the element. Each of its blocks holds one text node.
 * @returns the lines of each text.
 */
function linesOfText(root: HTMLElement): string[][] {
  const texts: string[][] = []
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
  const range = document.createRange()
  while (walker.nextNode()) {
    const text = walker.currentNode as Text
    const found = new Map<number, string[]>()
    for (const word of text.data.matchAll(/[^\s\u00a0]+/g)) {
      range.setStart(text, word.index)
      range.setEnd(text, word.index + word[0].length)
      const top = Math.round(range.getClientRects()[0]!.top)
      found.set(top, [...(found.get(top) ?? []), word[0]])
    }
    if (found.size > 0) {
      texts.push([...found.values()].map((line) => line.join(" ")))
    }
  }
  return texts
}

/** Words of a school's news, many with a ligature of Roboto (ff, fi, fl). */
const WORDS =
  "az és iskola tanulói tanárai szervezik fellépés délután gyűjtés figyelem film fizika grafika profil offline effektus affin koffein differenciált puffer refflektor fiatal felfedezés osztályfőnök nyílt nap szeptemberben kilencedik évfolyam verseny eredményhirdetés konfliktus filozófia könyvtár szülői értekezlet".split(
    " "
  )

/**
 * Blocks of invented text, the same in every run: ends of lines that fall at
 * many different places.
 *
 * @param count - how many.
 * @param length - the words of the shortest one.
 * @param block - makes a block's HTML from its text.
 * @returns the blocks' HTML.
 */
function blocks(
  count: number,
  length: number,
  block: (text: string) => string
): string {
  // The minimal standard generator, whose seed the length is.
  let state = length
  const next = (below: number) => {
    state = (state * 48271) % 2147483647
    return state % below
  }
  return Array.from({ length: count }, () => {
    let text = ""
    for (let left = length + next(length); left > 0; left--) {
      // Every sixth gap or so is a no-break space, as Word writes them.
      text += WORDS[next(WORDS.length)]! + (next(6) === 0 ? "\u00a0" : " ")
    }
    return block(text.trim())
  }).join("")
}

/** The transparent colour, as every engine computes it. */
const TRANSPARENT = "rgba(0, 0, 0, 0)"

/** A body with every element of content-v1 that the stylesheet names. */
const EVERY_ELEMENT =
  "<h1>Egy</h1><h2>Kettő</h2><h3>Három</h3><h4>Négy</h4>" +
  '<p>Az <a href="https://example.com/" target="_blank" rel="noopener noreferrer">oldal</a>, H<sub>2</sub>O, m<sup>2</sup></p>' +
  "<ul><li>egy<ul><li>belső</li></ul></li></ul><ol><li>egy</li></ol>" +
  "<blockquote>Idézet</blockquote><hr>" +
  `${TABLE}${TBODY}<tr><th>a</th><td>b</td></tr>` +
  "<tr><td>c</td><td><p>d</p><p>e</p></td></tr></tbody></table>" +
  `<p><img src="/storage/uploads/a.jpg" alt="kép" style="${IMAGE_STYLE}"></p>`

/** The site's text colour, and the greys of its boxes and lines. */
const TEXT = "rgb(32, 33, 36)"
const GREY_100 = "rgb(245, 245, 245)"
const GREY_200 = "rgb(229, 229, 229)"
const GREY_600 = "rgb(82, 82, 82)"

/** A box in the middle of the 960 px page, at most 700 px wide. */
const COLUMN = { "max-width": "700px", "margin-left": "130px" }

/** What the four headings share. */
const HEADING = {
  ...COLUMN,
  "margin-bottom": "15px",
  "font-weight": "700",
  "text-wrap-style": "balance",
}

/** What the two kinds of list share. */
const LIST = {
  ...COLUMN,
  "margin-bottom": "21px",
  "padding-left": "24px",
  "list-style-position": "outside",
}

/** The `text-wrap` of running text, where the engine knows it (§11.5). */
const PRETTY = CSS.supports("text-wrap", "pretty") ? "pretty" : "auto"

/**
 * The look of each element of {@link EVERY_ELEMENT} (editor.md §11.3), by the
 * selector that finds it; `content` is the content's own element.
 */
const SITE_LOOK: Readonly<Record<string, Readonly<Record<string, string>>>> = {
  content: {
    color: TEXT,
    "font-size": "18px",
    "font-weight": "400",
    "line-height": "27.9px",
    "word-break": "break-word",
  },
  h1: { ...HEADING, "font-size": "26px", "margin-top": "52px" },
  h2: { ...HEADING, "font-size": "22px", "margin-top": "44px" },
  h3: { ...HEADING, "font-size": "20px", "margin-top": "40px" },
  h4: { ...HEADING, "font-size": "19px", "margin-top": "38px" },
  ":scope > p:has(a)": {
    width: "700px",
    "margin-top": "0px",
    "margin-bottom": "21px",
    "margin-left": "130px",
    "text-wrap-style": PRETTY,
  },
  a: { color: TEXT, "text-decoration-line": "underline" },
  sub: {
    "font-size": "13.5px",
    "line-height": "0px",
    position: "relative",
    bottom: "-3.375px",
    "vertical-align": "baseline",
  },
  sup: {
    "font-size": "13.5px",
    "line-height": "0px",
    position: "relative",
    top: "-6.75px",
    "vertical-align": "baseline",
  },
  ":scope > ul": LIST,
  ":scope > ol": LIST,
  "ul ul": { "margin-bottom": "0px", "padding-left": "24px" },
  "ol > li": { "text-wrap-style": PRETTY },
  blockquote: {
    ...COLUMN,
    width: "700px",
    "margin-bottom": "21px",
    "padding-top": "20px",
    "padding-left": "20px",
    "background-color": GREY_100,
    "border-top-left-radius": "8px",
    "border-left-width": "2px",
    "border-left-style": "solid",
    "border-left-color": GREY_600,
    "border-right-width": "0px",
    color: GREY_600,
    "font-style": "italic",
  },
  hr: {
    ...COLUMN,
    height: "2px",
    "background-color": GREY_200,
    "border-top-width": "0px",
  },
  table: {
    display: "block",
    "overflow-x": "auto",
    "text-wrap-mode": "nowrap",
    "max-width": "fit-content",
    "margin-bottom": "21px",
    "padding-top": "10px",
    "padding-left": "10px",
    "background-color": GREY_100,
    "border-top-left-radius": "8px",
    "border-collapse": "collapse",
    "font-size": "16px",
  },
  "tr:first-child": {
    "border-bottom-width": "1px",
    "border-bottom-style": "solid",
    "border-bottom-color": GREY_200,
  },
  "tr:last-child": { "border-bottom-width": "0px" },
  th: {
    "padding-top": "5px",
    "padding-left": "5px",
    "border-right-width": "1px",
    "border-right-style": "solid",
    "border-right-color": GREY_200,
  },
  "td:first-child": {
    "padding-top": "5px",
    "padding-left": "5px",
    "border-right-width": "1px",
    "border-right-style": "solid",
    "border-right-color": GREY_200,
  },
  "tr:last-child > td:last-child": { "border-right-width": "0px" },
  "td > p:last-child:not(:first-child)": { "margin-bottom": "0px" },
  img: { width: "700px", "border-top-left-radius": "8px" },
}

beforeEach(async () => {
  await page.viewport(1280, 900)
})

afterEach(() => {
  document.documentElement.classList.remove("dark")
  for (const element of storedElements.splice(0)) {
    element.remove()
  }
})

describe("the content as website_frontend2 shows it", () => {
  it("keeps the markers of typed lists, in either case of the letter", async () => {
    const { content } = await showBody(
      '<ol type="a"><li>a</li></ol><ol type="A"><li>b</li></ol>' +
        '<ol type="i"><li>c</li></ol><ol type="I"><li>d</li></ol>' +
        "<ol><li>e</li></ol><ul><li>f</li></ul>"
    )
    const markers = [...content.querySelectorAll("ol, ul")].map(
      (list) => getComputedStyle(list).listStyleType
    )
    expect(markers).toEqual([
      "lower-alpha",
      "upper-alpha",
      "lower-roman",
      "upper-roman",
      "decimal",
      "disc",
    ])
  })

  it.each(["in the editor", "as stored HTML", "in the preview"])(
    "gives every element the site's look, not Tailwind's (%s)",
    async (where) => {
      let content: HTMLElement
      if (where === "as stored HTML") {
        content = showStored(EVERY_ELEMENT)
      } else {
        ;({ content } = await showBody(EVERY_ELEMENT))
        if (where === "in the preview") {
          content = await openPreview()
        }
      }
      expect(getComputedStyle(content).fontFamily).toContain("Roboto")
      const look = Object.fromEntries(
        Object.entries(SITE_LOOK).map(([selector, expected]) => {
          const style = getComputedStyle(
            selector === "content" ? content : only(content, selector)
          )
          return [
            selector,
            Object.fromEntries(
              Object.keys(expected).map((property) => [
                property,
                style.getPropertyValue(property),
              ])
            ),
          ]
        })
      )
      expect(look).toEqual(SITE_LOOK)
    }
  )

  it.each(["desktop", "phone"] as const)(
    "breaks lines and tables where the stored body breaks them outside the editor and in the preview (%s)",
    async (viewport) => {
      const stored =
        blocks(24, 14, (text) => `<p>${text}</p>`) +
        blocks(8, 8, (text) => `<h2>${text}</h2>`) +
        blocks(8, 12, (text) => `<ul><li>${text}</li></ul>`) +
        blocks(8, 13, (text) => `<blockquote>${text}</blockquote>`) +
        `${TABLE}${TBODY}<tr>` +
        blocks(3, 2, (text) => `<td>${text}</td>`) +
        "</tr></tbody></table>" +
        `${TABLE}${TBODY}<tr>` +
        blocks(
          3,
          9,
          (text) =>
            `<td style="box-sizing: content-box; white-space: normal; width: 200px">${text}</td>`
        ) +
        "</tr></tbody></table>"
      const { content } = await showBody(stored)
      if (viewport === "phone") {
        fireEvent.click(
          screen.getByRole("button", { name: hu.editor.toolbar.phone })
        )
      }
      // The phone's page has 10 px of padding on both sides.
      const site = showStored(
        stored,
        viewport === "phone" ? 480 : 960,
        viewport
      )
      await loadRoboto(document)
      const siteLines = linesOfText(site)
      expect(linesOfText(content)).toEqual(siteLines)
      const widths = (root: HTMLElement) =>
        [...root.querySelectorAll("td")].map(
          (cell) => cell.getBoundingClientRect().width
        )
      const siteWidths = widths(site)
      /** How far the cells' widths are from the site's, at most. */
      const difference = (root: HTMLElement) => {
        const found = widths(root)
        expect(found).toHaveLength(6)
        return Math.max(
          ...found.map((width, index) => Math.abs(width - siteWidths[index]!))
        )
      }
      // WebKit's two layouts may differ by a fraction of a pixel.
      expect(difference(content)).toBeLessThan(0.5)
      const preview = await openPreview()
      await loadRoboto(preview.ownerDocument)
      await withoutScrollbar(preview)
      expect(linesOfText(preview)).toEqual(siteLines)
      expect(difference(preview)).toBeLessThan(0.5)
    }
  )

  it("shows a single paragraph of an item or a quote tight, and each of two apart", async () => {
    const { content } = await showBody(
      "<ul><li>egy</li></ul>" +
        "<ul><li>kettő<ul><li>belső</li></ul></li></ul>" +
        "<ul><li><p>három</p><p>négy</p></li></ul>" +
        "<blockquote>öt</blockquote><blockquote><p>hat</p><p>hét</p></blockquote>"
    )
    const margins = Object.fromEntries(
      [...content.querySelectorAll("p")].map((paragraph) => [
        paragraph.textContent,
        getComputedStyle(paragraph).marginBottom,
      ])
    )
    expect(margins).toEqual({
      egy: "0px",
      kettő: "0px",
      belső: "0px",
      három: "21px",
      négy: "21px",
      öt: "0px",
      hat: "21px",
      hét: "21px",
    })
  })

  it("keeps the text of a table's cell on one line, unless paragraphs are stored in it", async () => {
    const { content } = await showBody(
      `${TABLE}${TBODY}<tr><td style="white-space: nowrap">${LONG}</td></tr></tbody></table>` +
        `${TABLE}${TBODY}<tr><td>${LONG}</td></tr></tbody></table>` +
        `${TABLE}${TBODY}<tr><td><p>${LONG}</p><p>vége</p></td></tr></tbody></table>`
    )
    const [excel, plain, paragraphs] = [...content.querySelectorAll("table")]
    expect(lines(only(excel!, "p"))).toBe(1)
    expect(lines(only(plain!, "p"))).toBe(1)
    // `text-wrap: pretty` also lets a stored paragraph wrap, on the site too
    // (editor.md §11.3); Playwright's Firefox does not know the value, and
    // keeps the table's `nowrap`, as the site does there.
    const wraps = CSS.supports("text-wrap", "pretty")
    expect(lines(paragraphs!.querySelector("p")!) > 1).toBe(wraps)
    // A table that is wider than the page scrolls in its own box.
    expect(excel!.scrollWidth).toBeGreaterThan(excel!.clientWidth)
    expect(excel!.offsetWidth).toBeLessThanOrEqual(960)
  })

  it("declares Roboto in 400 and 700, and no italic face", async () => {
    await showBody("<p>egy <em>kettő</em> <strong>három</strong></p>")
    const faces = [...document.fonts]
    const roboto = faces.filter(({ family }) => /\broboto\b/i.test(family))
    expect(new Set(roboto.map(({ weight }) => weight))).toEqual(
      new Set(["400", "700"])
    )
    expect(faces.filter(({ style }) => style !== "normal")).toEqual([])
    // The Hungarian letters are in the files.
    await document.fonts.load('400 18px "Roboto"', "árvíztűrő")
    expect(document.fonts.check('400 18px "Roboto"', "árvíztűrő")).toBe(true)
  })
})

describe("the box", () => {
  it("is 960 px wide in every window, scrolled inside the editor", async () => {
    await page.viewport(800, 900)
    const { content } = await showBody("<p>Szöveg</p>")
    expect(content.offsetWidth).toBe(960)
    const container = screen.getByTestId("editing-surface")
    expect(container.scrollWidth).toBe(960)
    expect(container.clientWidth).toBeLessThan(800)
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(800)
    container.scrollLeft = 200
    expect(container.scrollLeft).toBeGreaterThan(0)
  })

  it("shows the phone's width and sizes at „Telefonnézet”", async () => {
    const { content } = await showBody(
      "<h1>Egy</h1><h2>Kettő</h2><h3>Három</h3><h4>Négy</h4><p>Szöveg</p>"
    )
    const button = screen.getByRole("button", {
      name: hu.editor.toolbar.phone,
    })
    fireEvent.click(button)
    expect(button).toHaveAttribute("aria-pressed", "true")
    expect(content.offsetWidth).toBe(500)
    expect(only(content, "p").offsetWidth).toBe(480)
    const sizes = () =>
      [content, ...content.querySelectorAll("h1, h2, h3, h4")].map(
        (element) => getComputedStyle(element).fontSize
      )
    expect(sizes()).toEqual(["16px", "21px", "17px", "15px", "14px"])
    fireEvent.click(button)
    expect(content.offsetWidth).toBe(960)
    expect(sizes()).toEqual(["18px", "26px", "22px", "20px", "19px"])
  })

  it("stays white and light under the dark theme", async () => {
    document.documentElement.classList.add("dark")
    const { content } = await showBody("<p>Szöveg</p>")
    const style = getComputedStyle(content)
    expect(style.backgroundColor).toBe("rgb(255, 255, 255)")
    expect(style.color).toBe("rgb(32, 33, 36)")
    expect(style.colorScheme).toBe("light")
  })
})

describe("the chrome of an image", () => {
  it.each(["light", "dark"])(
    "keeps its Tailwind styles inside the content (%s theme)",
    async (theme) => {
      document.documentElement.classList.toggle("dark", theme === "dark")
      const { content } = await showBody(IMAGE)
      const badge = await screen.findByRole("button", {
        name: hu.editor.image.alt_missing,
      })
      const style = getComputedStyle(badge)
      expect(style.backgroundColor).not.toBe(TRANSPARENT)
      expect(style.paddingLeft).toBe("8px")
      expect(style.display).toMatch(/flex/)
      expect(badge.offsetHeight).toBe(24)
      const bar = only(content, "p [contenteditable=false][data-vfg-ui]")
      const page = getComputedStyle(bar)
      expect(page.display).toBe("flex")
      expect(page.paddingLeft).toBe("4px")
      // The bar has the theme's ground, on which its buttons can be read.
      expect(page.backgroundColor).toBe(
        getComputedStyle(document.body).backgroundColor
      )
      expect(page.color).toBe(getComputedStyle(document.body).color)
    }
  )

  it("stands in a paragraph with the site's margin, the image at its width", async () => {
    const { content } = await showBody(IMAGE)
    const image = await waitFor(() => only(content, "img[data-drag-handle]"))
    expect(image.offsetWidth).toBe(350)
    const style = getComputedStyle(image)
    expect(style.borderRadius).toBe("8px")
    const paragraph = getComputedStyle(image.closest("p")!)
    expect(paragraph.marginBottom).toBe("21px")
    // Its height is known before the file has loaded. The height itself is no
    // sure thing here, where no file is: WebKit drops it once a load fails.
    expect(style.aspectRatio).toBe("auto 1 / 0.5")
  })
})

describe("the marks of a selection", () => {
  it("colours the selected cells and no other", async () => {
    const { content } = await showBody(
      `${TABLE}${TBODY}<tr><td>egy</td><td>kettő</td><td>három</td></tr></tbody></table>`
    )
    const editor = editorOf(content)
    const positions: number[] = []
    editor.state.doc.descendants((node, position) => {
      if (node.type.name === "tableCell") {
        positions.push(position)
      }
    })
    act(() => {
      editor.commands.setCellSelection({
        anchorCell: positions[0]!,
        headCell: positions[1]!,
      })
    })
    const shadows = [...content.querySelectorAll("td")].map(
      (cell) => getComputedStyle(cell).boxShadow
    )
    const mark = expect.stringMatching(/^rgba\(37, 99, 235, 0\.2\) .* inset$/)
    expect(shadows).toEqual([mark, mark, "none"])
  })

  it("outlines a selected image while the editor has the focus", async () => {
    const { content } = await showBody(`<p>Szöveg</p>${IMAGE}`)
    const editor = editorOf(content)
    act(() => {
      editor.commands.setNodeSelection(editor.state.doc.firstChild!.nodeSize)
    })
    const outline = () => {
      const style = getComputedStyle(only(content, ".ProseMirror-selectednode"))
      return `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor}`
    }
    expect(outline()).toMatch(/^none /)
    act(() => {
      editor.view.focus()
    })
    await waitFor(() => {
      expect(outline()).toBe("solid 2px rgb(37, 99, 235)")
    })
  })
})

/**
 * Types at the end of an element as the engine's own editing does, without a
 * real pointer or keyboard: Playwright's clicks hang now and then in Firefox
 * while other test files run in the same browser.
 *
 * @param element - the element, in the editor's content.
 * @param command - the editing command: `insertText`, or `delete`, which is
 *   Backspace.
 * @param text - the text to insert.
 */
function editAtEnd(
  element: HTMLElement,
  command: "insertText" | "delete",
  text?: string
): void {
  act(() => {
    element.closest<HTMLElement>("[contenteditable=true]")!.focus()
    const selection = getSelection()!
    selection.selectAllChildren(element)
    selection.collapseToEnd()
    expect(document.execCommand(command, false, text)).toBe(true)
  })
}

describe("typing on the surface", () => {
  it.each([
    ["a paragraph", "<p>egy</p>", "<p>egy ket</p>"],
    [
      "a table's cell",
      `${TABLE}${TBODY}<tr><td style="white-space: nowrap">egy</td></tr></tbody></table>`,
      ">egy ket</td>",
    ],
  ])("keeps the spaces typed in %s as spaces", async (_, stored, expected) => {
    const { content, onSubmit } = await showBody(stored)
    // How far the text reaches, its last space included.
    const width = () => {
      const range = document.createRange()
      range.selectNodeContents(only(content, "p"))
      return range.getBoundingClientRect().width
    }
    const before = width()
    editAtEnd(only(content, "p"), "insertText", " ")
    // The space at the end has a width at once, and is one: in collapsed text
    // the engines put U+00A0 there instead, which a save would store.
    await waitFor(() => {
      expect(width()).toBeGreaterThan(before)
    })
    expect(only(content, "p").textContent).toBe("egy ")
    editAtEnd(only(content, "p"), "insertText", "ket")
    await waitFor(() => {
      expect(content).toHaveTextContent("egy ket")
    })
    // The editor sends a change to the form at once when it loses the focus,
    // as it does under a real pointer on the button.
    fireEvent.blur(content)
    fireEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))
    await waitFor(() => {
      expect(onSubmit).toHaveBeenCalled()
    })
    expect(onSubmit.mock.calls[0]![0].content).toContain(expected)
  })

  it("shows the hint of an empty editor on the white page", async () => {
    document.documentElement.classList.add("dark")
    const { content } = await showBody("<p>x</p>")
    editAtEnd(only(content, "p"), "delete")
    await waitFor(() => {
      expect(only(content, "p")).toHaveClass("is-editor-empty")
    })
    const hint = getComputedStyle(only(content, "p"), "::before")
    expect(hint.content).toBe(`"${hu.editor.placeholder}"`)
    expect(hint.color).toBe("rgb(115, 115, 115)")
  })
})
