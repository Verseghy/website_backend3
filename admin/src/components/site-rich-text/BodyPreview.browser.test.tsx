/**
 * The preview's frame in real browsers (editor.md §12): the site's sizes at
 * its two widths, a height that follows the content, the part of a page that a
 * narrow window shows first, and the frame's isolation without the admin's
 * Content-Security-Policy, which Vite's servers do not send. How the coming
 * site's elements look in it is tested beside the editing surface's
 * (`EditingSurface.browser.test.tsx`); what the live site does differently,
 * which is why the preview has it (editor.md §11.4), is tested here.
 */
import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { CoreAdminContext } from "ra-core"
import { useState } from "react"
import { afterEach, beforeEach, describe, expect, it } from "vitest"
import { page, server } from "vitest/browser"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"
import { angularRenderers } from "@/rich-text/preview/angular/renderer"
import { frontend2Renderer } from "@/rich-text/preview/frontend2/renderer"
import {
  PREVIEW_PAGE,
  previewDocument,
  type PublicPage,
} from "@/rich-text/preview/preview-document"
import { MAX_HEIGHT, PreviewFrame } from "@/rich-text/preview/PreviewFrame"

import { BodyPreview } from "./BodyPreview"
import type { PreviewSite } from "./preview-sites"

/** What a test's preview shows. */
interface PreviewProps {
  /** The body. */
  readonly html: string
  /** What it belongs to, by default a post. */
  readonly publicPage?: PublicPage
}

/**
 * The preview with the state that the body editor holds for it.
 *
 * @param props - see {@link PreviewProps}.
 */
function Preview({ html, publicPage = "post" }: PreviewProps) {
  const [phone, setPhone] = useState(false)
  const [site, setSite] = useState<PreviewSite>("frontend2")
  return (
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <BodyPreview
        html={html}
        document={document}
        publicPage={publicPage}
        site={site}
        onSiteChange={setSite}
        phone={phone}
        onPhoneChange={setPhone}
      />
    </CoreAdminContext>
  )
}

/** What a screen reader calls the frame, by the site that it shows. */
const frameName = (site: PreviewSite) =>
  hu.editor.preview.frame.replace("%{site}", hu.editor.preview[site])

/** The preview's frame, whichever site it shows. */
const frame = () =>
  screen.getByTitle<HTMLIFrameElement>(
    (title) =>
      title === frameName("frontend2") || title === frameName("angular")
  )

/**
 * An element of the frame's document, once it is there.
 *
 * @param selector - finds the element.
 * @returns the element.
 */
const inFrame = (selector: string) =>
  waitFor(() => {
    const found =
      frame().contentDocument?.querySelector<HTMLElement>(selector) ?? null
    expect(found, selector).not.toBeNull()
    return found!
  })

/**
 * Shows a body in the preview.
 *
 * @param html - the body.
 * @returns the element that holds the whole page, and Testing Library's
 *   `rerender` for another body.
 */
async function showPreview(html: string) {
  const { rerender } = render(<Preview html={html} />)
  const shown = await inFrame(PREVIEW_PAGE)
  return {
    shown,
    /** Shows another body in its place. */
    change: (other: string) => rerender(<Preview html={other} />),
  }
}

/**
 * Shows a body as the live site does.
 *
 * @param props - see {@link PreviewProps}.
 * @returns the site's `article`, which holds the body, once its fonts are
 *   there and the frame is as high as its page: until then Chromium shows a
 *   scrollbar, which moves the middle of the window.
 */
async function showLive(props: PreviewProps) {
  render(<Preview {...props} />)
  fireEvent.click(
    screen.getByRole("button", { name: hu.editor.preview.angular })
  )
  expect(frame().title).toBe(frameName("angular"))
  const article = await inFrame("article")
  await frame().contentDocument!.fonts.ready
  await waitFor(() => {
    const { contentDocument: shown, contentWindow: view } = frame()
    expect(shown!.documentElement.clientWidth).toBe(view!.innerWidth)
  })
  return article
}

/** Presses the button of the phone's width. */
const showPhone = () =>
  fireEvent.click(
    screen.getByRole("button", {
      name: hu.editor.preview.phone.replace("%{width}", "500"),
    })
  )

/** Expects the frame to be as high as its page, with no scrollbar in it. */
const expectWholePage = (shown: HTMLElement) =>
  waitFor(() => {
    const height = shown.getBoundingClientRect().height
    expect(height).toBeGreaterThan(0)
    expect(frame().clientHeight).toBe(Math.ceil(height))
    const root = frame().contentDocument!.documentElement
    expect(root.scrollHeight).toBeLessThanOrEqual(root.clientHeight)
  })

beforeEach(async () => {
  await page.viewport(1400, 900)
})

afterEach(() => {
  delete document.documentElement.dataset.reached
})

describe("the frame's window", () => {
  it("has the site's sizes of a desktop, and of a phone", async () => {
    const { shown } = await showPreview("<h1>Cím</h1><p>Szöveg</p>")
    const sizes = () => {
      const paragraph = shown.querySelector("p")!
      return {
        window: frame().contentWindow!.innerWidth,
        paragraph: paragraph.getBoundingClientRect().width,
        text: getComputedStyle(paragraph).fontSize,
        heading: getComputedStyle(shown.querySelector("h1")!).fontSize,
      }
    }
    expect(sizes()).toEqual({
      window: 1280,
      paragraph: 700,
      text: "18px",
      heading: "26px",
    })
    showPhone()
    await waitFor(() => {
      expect(sizes()).toEqual({
        window: 500,
        paragraph: 480,
        text: "16px",
        heading: "21px",
      })
    })
  })

  it("is as high as its page, whatever the body and the width are", async () => {
    const { shown, change } = await showPreview("<p>Rövid</p>")
    await expectWholePage(shown)
    const short = frame().clientHeight
    // Beside the text a block that is twice as high as it is wide, so much
    // lower on the phone: how high the text is depends on the machine's
    // fonts, and with some it is as high on the phone as on the desktop.
    change(
      `<p>${"Hosszú szöveg. ".repeat(40)}</p>` +
        '<p style="aspect-ratio: 1 / 2"></p>'
    )
    const long = await waitFor(async () => {
      const found = await inFrame(PREVIEW_PAGE)
      expect(found).toHaveTextContent("Hosszú")
      return found
    })
    await expectWholePage(long)
    const desktop = frame().clientHeight
    expect(desktop).toBeGreaterThan(short)
    showPhone()
    await waitFor(() => {
      expect(frame().clientHeight).toBeLessThan(desktop)
    })
    await expectWholePage(long)
    expect(frame().clientHeight).toBeGreaterThan(short)
  })

  it("grows with a page that grows later, as when an image has loaded", async () => {
    const { shown } = await showPreview("<p>Szöveg</p>")
    await expectWholePage(shown)
    const before = frame().clientHeight
    shown.querySelector("p")!.style.height = "700px"
    await waitFor(() => {
      expect(frame().clientHeight).toBeGreaterThan(before + 500)
    })
    await expectWholePage(shown)
  })

  it("shows the whole of a page that is wider than its window", async () => {
    // The stored width of an image may be more than the phone has. The
    // scrollbar that such a page gets takes room from the frame's height,
    // here only in Chromium (`vitest.browser.config.ts`).
    const { shown } = await showPreview(
      '<p>Szöveg</p><hr style="width: 900px; max-width: none"><p>Vége</p>'
    )
    showPhone()
    await waitFor(() => {
      const root = frame().contentDocument!.documentElement
      expect(root.clientWidth).toBeLessThanOrEqual(500)
      expect(root.scrollWidth).toBeGreaterThan(900)
      expect(root.clientHeight).toBe(
        Math.ceil(shown.getBoundingClientRect().height)
      )
      if (server.browser === "chromium") {
        expect(frame().clientHeight).toBeGreaterThan(root.clientHeight)
      }
    })
  })

  it("stops growing at its limit when the page grows with it", async () => {
    render(
      <PreviewFrame
        srcDoc={previewDocument(
          frontend2Renderer,
          '<p style="height: 200vh">Szöveg</p>',
          document
        )}
        viewport={{ width: 1280, textStart: 0 }}
        title={frameName("frontend2")}
      />
    )
    await waitFor(
      () => {
        expect(frame().clientHeight).toBe(MAX_HEIGHT)
      },
      { timeout: 20_000 }
    )
  })

  it("begins with the text in a narrow window, and in the middle in a wide one", async () => {
    await page.viewport(1000, 900)
    await showPreview("<p>Szöveg</p>")
    const container = frame().parentElement!
    // (1280 - 1000) / 2: the page is in the middle.
    expect(container.scrollLeft).toBe(140)
    showPhone()
    expect(container.scrollLeft).toBe(0)
    await page.viewport(400, 900)
    fireEvent.click(
      screen.getByRole("button", {
        name: hu.editor.preview.desktop.replace("%{width}", "1280"),
      })
    )
    expect(container.scrollLeft).toBe(280)
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(400)
  })

  it("stays white and light under the dark theme", async () => {
    document.documentElement.classList.add("dark")
    try {
      const { shown } = await showPreview("<p>Szöveg</p>")
      expect(getComputedStyle(frame()).backgroundColor).toBe(
        "rgb(255, 255, 255)"
      )
      const style = getComputedStyle(shown.querySelector("p")!)
      expect(style.color).toBe("rgb(32, 33, 36)")
      expect(style.colorScheme).toBe("light")
    } finally {
      document.documentElement.classList.remove("dark")
    }
  })

  it("keeps the kinds of lists, and the place of an image that has not loaded", async () => {
    // editor.md §11.5: the editing surface needs help for both, the site's
    // own document has none of the admin's styles.
    const { shown } = await showPreview(
      '<ol type="a"><li>a</li></ol><ol type="I"><li>b</li></ol>' +
        '<p><img src="/storage/nincs.jpg" width="350" height="175" style="display: block; height: auto; max-width: 100%; width: 350px"></p>'
    )
    expect(
      [...shown.querySelectorAll("ol")].map(
        (list) => getComputedStyle(list).listStyleType
      )
    ).toEqual(["lower-alpha", "upper-roman"])
    expect(getComputedStyle(shown.querySelector("img")!).aspectRatio).toBe(
      "auto 350 / 175"
    )
  })

  it("gives an empty paragraph no line, as the site gives it none", async () => {
    // The editor shows a line there to type in, and one after a last <br>
    // (editor.md §13.7); an editor who spaces text with either sees here
    // that the site does not.
    const { shown } = await showPreview("<p>Szöveg</p><p></p><p>Szöveg<br></p>")
    const [line, empty, broken] = [...shown.querySelectorAll("p")].map(
      (paragraph) => paragraph.getBoundingClientRect().height
    )
    expect(empty).toBe(0)
    expect(line).toBeGreaterThan(0)
    expect(broken).toBeCloseTo(line!, 1)
  })
})

describe("the live site", () => {
  /** An image of 40 × 20 px, which needs no server. */
  const IMAGE =
    "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='40' height='20'/%3E"

  /** A table that is wider than either page's box. */
  const WIDE_TABLE = `<table><tbody><tr>${"<td>Széles cella</td>".repeat(20)}</tr></tbody></table>`

  /**
   * The place of an element in the site's window, in whole px.
   *
   * @param element - the element.
   */
  const place = (element: Element) => {
    const { x, width } = element.getBoundingClientRect()
    return { x: Math.round(x), width: Math.round(width) }
  }

  it("has its own sizes of the headings, on a desktop and on a phone", async () => {
    const article = await showLive({
      html: "<h1>1</h1><h2>2</h2><h3>3</h3><h4>4</h4><p>Szöveg</p>",
    })
    const sizes = () =>
      [...article.children].map((element) =>
        Number.parseFloat(getComputedStyle(element).fontSize).toFixed(1)
      )
    // editor.md §11.4; the coming site has 26, 22, 20 and 19 px.
    expect(sizes()).toEqual(["36.0", "27.0", "21.1", "18.0", "18.0"])
    expect(place(article.querySelector("p")!)).toEqual({ x: 290, width: 700 })
    showPhone()
    // The title's rule for a phone, 24 px, is not for an `h1` of the body.
    await waitFor(() => {
      expect(sizes()).toEqual(["32.0", "24.0", "18.7", "16.0", "16.0"])
    })
    expect(place(article.querySelector("p")!)).toEqual({ x: 20, width: 460 })
  })

  it("has the light italic, which the admin's own page does not get", async () => {
    // The coming site has no italic face: its `em` is synthesised, and so is
    // the editor's as long as the admin declares none (editor.md §11.3).
    const italics = (shown: Document) =>
      [...shown.fonts]
        .filter(
          ({ family, style }) =>
            /^"?Roboto"?$/.test(family) && style === "italic"
        )
        .map(({ weight }) => weight)
    await showLive({ html: "<p><em>dőlt</em></p>" })
    const live = frame().contentDocument!
    expect(new Set(italics(live))).toEqual(new Set(["300"]))
    await waitFor(() => {
      expect(
        [...live.fonts].some(
          ({ style, status }) => style === "italic" && status === "loaded"
        )
      ).toBe(true)
    })
    expect(italics(document)).toEqual([])
  })

  it.each([
    ["post", { x: 140, width: 1000 }],
    ["page", { x: 175, width: 930 }],
  ] as const)(
    "gives a table and an image without a width the whole box of a %s",
    async (publicPage, box) => {
      const article = await showLive({
        publicPage,
        html:
          `<p>Szöveg</p><p>Kép: <img src="${IMAGE}"></p>` +
          `<p><img src="${IMAGE}" style="width: 350px"></p>` +
          // The stored width is ignored on the live site.
          '<table style="width: 300px"><tbody><tr><td>a</td></tr></tbody></table>',
      })
      // Each image has left its paragraph and stands in front of it.
      expect(
        [...article.children].map(({ localName, textContent }) => [
          localName,
          textContent,
        ])
      ).toEqual([
        ["p", "Szöveg"],
        ["img", ""],
        ["p", "Kép: "],
        ["img", ""],
        ["p", ""],
        ["table", "a"],
      ])
      const [text, wide, , bounded, , table] = [...article.children].map(place)
      expect(place(article)).toEqual(box)
      expect(text).toEqual({ x: 290, width: 700 })
      expect(wide).toEqual(box)
      expect(bounded).toEqual({ x: 465, width: 350 })
      expect(table).toEqual(box)
    }
  )

  it.each([
    // The whole page grows with the table, 20 px on either side of it, and
    // scrolls sideways (editor.md §11.4, the row of the phone's width).
    ["post", { x: 20, width: 1000 }, 1040],
    // The table scrolls in its own box.
    ["page", { x: 20, width: 460 }, 500],
  ] as const)(
    "shows on a phone what a wide table does to a %s",
    async (publicPage, box, scrollWidth) => {
      const article = await showLive({
        publicPage,
        html: `<p>Szöveg</p>${WIDE_TABLE}`,
      })
      showPhone()
      const table = article.querySelector("table")!
      await waitFor(() => {
        expect(frame().contentWindow!.innerWidth).toBe(500)
        expect(place(table)).toEqual(box)
      })
      expect(table.scrollWidth).toBeGreaterThan(1000)
      expect(frame().contentDocument!.documentElement.scrollWidth).toBe(
        scrollWidth
      )
    }
  )

  it.each(["post", "page"] as const)(
    "has a frame as high as the page of a %s, though the site's is as high as its window",
    async (publicPage) => {
      await showLive({ publicPage, html: "<p>Szöveg</p>".repeat(3) })
      const shown = await inFrame(PREVIEW_PAGE)
      await expectWholePage(shown)
      expect(frame().clientHeight).toBeLessThan(300)
    }
  )
})

describe("the frame's isolation without the served policy", () => {
  it.each([
    [
      "put into the document as it is",
      // `previewDocument` takes the link's address off.
      (hostile: string) =>
        previewDocument(frontend2Renderer, "", document).replace(
          "</body>",
          () => `${hostile}</body>`
        ),
    ],
    [
      "as the live site shows it",
      (hostile: string) =>
        previewDocument(angularRenderers.post, hostile, document),
    ],
  ])(
    "runs no script of a body that nothing has cleaned, %s",
    async (_name, documentOf) => {
      // editor.md §12.2: the sandbox alone holds, whatever a renderer lets by.
      const reach = "parent.document.documentElement.dataset.reached = '1'"
      const hostile =
        `<script>${reach}</script>` +
        `<img src="data:," onerror="${reach}">` +
        `<svg onload="${reach}"></svg>` +
        `<iframe srcdoc="<script>parent.${reach}</script>"></iframe>` +
        `<a id="link" href="javascript:${reach}">a</a>` +
        '<p id="end">Vége</p>'
      // The same markup in a frame without a sandbox does reach the page, so
      // the attack works.
      const open = document.createElement("iframe")
      open.srcdoc = hostile
      document.body.append(open)
      try {
        await waitFor(() => {
          expect(document.documentElement.dataset.reached).toBe("1")
        })
      } finally {
        open.remove()
      }
      delete document.documentElement.dataset.reached

      render(
        <PreviewFrame
          srcDoc={documentOf(hostile)}
          viewport={{ width: 1280, textStart: 0 }}
          title={frameName("frontend2")}
        />
      )
      const loaded = new Promise((resolve) => {
        frame().addEventListener("load", resolve, { once: true })
      })
      await inFrame("#end")
      const link = await inFrame("#link")
      await loaded
      link.click()
      await new Promise((resolve) => setTimeout(resolve, 300))
      expect(document.documentElement.dataset.reached).toBeUndefined()
      expect(frame().contentDocument?.querySelector("#end")).not.toBeNull()
    }
  )
})
