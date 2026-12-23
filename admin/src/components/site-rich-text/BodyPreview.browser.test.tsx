/**
 * The preview's frame in real browsers (editor.md §12): the site's sizes at
 * its two widths, a height that follows the content, the part of a page that a
 * narrow window shows first, and the frame's isolation without the admin's
 * Content-Security-Policy, which Vite's servers do not send. How the site's
 * elements look in it is tested beside the editing surface's
 * (`EditingSurface.browser.test.tsx`).
 */
import { fireEvent, render, screen, waitFor } from "@testing-library/react"
import { CoreAdminContext } from "ra-core"
import { useState } from "react"
import { afterEach, beforeEach, describe, expect, it } from "vitest"
import { page, server } from "vitest/browser"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"
import { frontend2Renderer } from "@/rich-text/preview/frontend2/renderer"
import {
  PREVIEW_PAGE,
  previewDocument,
} from "@/rich-text/preview/preview-document"
import { MAX_HEIGHT, PreviewFrame } from "@/rich-text/preview/PreviewFrame"

import { BodyPreview } from "./BodyPreview"

/**
 * The preview with the state that the body editor holds for it.
 *
 * @param props - `html`: the body.
 */
function Preview({ html }: { readonly html: string }) {
  const [phone, setPhone] = useState(false)
  return (
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <BodyPreview
        html={html}
        document={document}
        phone={phone}
        onPhoneChange={setPhone}
      />
    </CoreAdminContext>
  )
}

/** The preview's frame. */
const frame = () =>
  screen.getByTitle<HTMLIFrameElement>(hu.editor.preview.frame)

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
        title={hu.editor.preview.frame}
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

describe("the frame's isolation without the served policy", () => {
  it("runs no script of a body that nothing has cleaned", async () => {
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
        // Put in as it is: `previewDocument` takes the link's address off.
        srcDoc={previewDocument(frontend2Renderer, "", document).replace(
          "</body>",
          () => `${hostile}</body>`
        )}
        viewport={{ width: 1280, textStart: 0 }}
        title={hu.editor.preview.frame}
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
  })
})
