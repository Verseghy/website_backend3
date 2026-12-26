/**
 * The body editor's „Előnézet” in Chromium, Firefox and WebKit (editor.md
 * §12.2, §13.7), in the built admin under the Content-Security-Policy that
 * the server sends with it (the `engine-*` projects of
 * `playwright.config.ts`).
 *
 * **Isolation.** The preview shows what the form holds, which the server's
 * sanitiser may not have seen yet. So a hostile body is shown in it, and:
 * no script of it runs, no request of it reaches another host, no link and no
 * form leads anywhere, and the admin's page, cookies and storage stay as they
 * were. Once as the preview shows it, cleaned by the coming site's own steps
 * and with no address on a link; once as the live site has it, whose renderer
 * has no cleaning step, so that only its links lose their addresses, and
 * whatever would give them one (`hiddenLinks`); and once with the same markup
 * put into the frame's document as it is, where only the sandbox and the two
 * policies are left: those must hold alone, so that no mistake of a renderer,
 * or of DOMPurify, opens the admin. A control first shows the same markup
 * (`hostile-body.ts`) in a page of its own, where every part of it does act,
 * so a silent part is a stopped one. A body on which the live site's step
 * fails is shown as a line of text, and the form goes on.
 *
 * As the preview shows it, every element is also clicked in the ways that
 * open a link in a new tab (`CLICKS`). The sandbox does not stop those,
 * so the markup put in as it is gets plain clicks only: there, Chromium and
 * Firefox do open such a tab, without a way back to the admin.
 *
 * **Geometry.** The tables, cells, images, embeds and paragraphs of golden
 * bodies have the same place and size in the editor as in the preview, which
 * has the site's own stylesheet and page, within 1 px; and the same on the
 * two sites, in a desktop window, whose text column both have in the middle.
 * On a phone the sites have different margins, and what the live one does
 * there and with wide content is in `BodyPreview.browser.test.tsx`.
 *
 * The API is answered here (`body-preview.ts` says why), so these tests need
 * no seed account. The isolation's tests are without the guard of
 * `fixtures.ts`, because the browsers report what they stop as errors.
 */
import { readFile } from "node:fs/promises"

import type { BrowserContext, Page } from "@playwright/test"

import {
  answerPage,
  chooseSite,
  expectPreviewShown,
  openAnsweredBody,
  openPreview,
  SITE_BODY,
  type Site,
} from "./body-preview.ts"
import { expect, test as guardedTest } from "./fixtures.ts"
import {
  CLICKS,
  clicks,
  hiddenLinks,
  hostileBody,
  isolation,
  laterLink,
  refresh,
  requests,
  SCRIPTS,
  scriptsOf,
  SETTLE_MS,
  WITHOUT_ADDRESS,
  type Click,
} from "./hostile-body.ts"
import { imageFixture } from "./image-field.ts"

/**
 * Clicks an element of the preview's document with the mouse.
 *
 * @param page - the admin's page.
 * @param id - the element's id.
 * @param click - how.
 */
async function clickInPreview(
  page: Page,
  id: string,
  { button, key }: Click
): Promise<void> {
  const place = await page.evaluate((id) => {
    const frame = document.querySelector<HTMLIFrameElement>(
      "[data-testid=body-preview] iframe"
    )!
    const element = frame.contentDocument!.getElementById(id)!
    element.scrollIntoView({ block: "center" })
    const outer = frame.getBoundingClientRect()
    const inner = element.getBoundingClientRect()
    const x = inner.left + inner.width / 2
    const y = inner.top + inner.height / 2
    return {
      x: outer.left + x,
      y: outer.top + y,
      there:
        document.elementFromPoint(outer.left + x, outer.top + y) === frame &&
        frame.contentDocument!.elementFromPoint(x, y) === element,
    }
  }, id)
  expect(place.there, `${id} is under the mouse`).toBe(true)
  if (key !== undefined) {
    await page.keyboard.down(key)
  }
  await page.mouse.click(place.x, place.y, { button })
  if (key !== undefined) {
    await page.keyboard.up(key)
  }
}

/** What the preview's frame shows and may do, as the admin's page sees it. */
const previewState = (page: Page) =>
  page.evaluate(() => {
    const frame = document.querySelector<HTMLIFrameElement>(
      "[data-testid=body-preview] iframe"
    )!
    return {
      sandbox: frame.getAttribute("sandbox"),
      address: frame.contentDocument?.URL,
      links: frame.contentDocument?.links.length,
      end: frame.contentDocument?.getElementById("end")?.textContent,
    }
  })

/**
 * Counts the elements of the hostile body that a cleaning would take off.
 *
 * @param page - the admin's page, with the preview open.
 */
const hostileElements = (page: Page) =>
  page.evaluate(
    () =>
      document
        .querySelector<HTMLIFrameElement>("[data-testid=body-preview] iframe")!
        .contentDocument!.querySelectorAll(
          "script, style, link, base, meta[http-equiv=refresh], iframe, object, embed, form, [onerror], [onload], [ontoggle]"
        ).length
  )

isolation.describe("a hostile body in the preview", () => {
  // Each test waits a while for things that must not happen.
  isolation.describe.configure({ timeout: 90_000 })

  isolation(
    "acts in every way in a page without the preview's protection",
    async ({ page, otherHost, browserName }) => {
      const ran = scriptsOf(page)
      const asks = requests(otherHost.origin)
      await page.goto(
        otherHost.serve(
          Object.values(SCRIPTS).join("") + Object.values(asks).join("")
        )
      )
      await expect
        .poll(() => [...new Set(ran)].sort())
        .toEqual(Object.keys(SCRIPTS).sort())
      await expect
        .poll(() => otherHost.asked())
        .toEqual(Object.keys(asks).sort())
      expect(
        await page.evaluate(() => localStorage.getItem("reached"))
      ).not.toBeNull()

      for (const [id, html] of Object.entries(clicks(otherHost.origin))) {
        otherHost.forget()
        await page.goto(otherHost.serve(html))
        await page.locator(`#${id}`).click()
        await expect.poll(() => [...otherHost.asked(), ...ran]).toContain(id)
      }
      for (const id of ["self", ...Object.keys(hiddenLinks(""))]) {
        for (const { button, key } of CLICKS) {
          // Firefox opens an address from an animation with a plain click
          // only, which the loop above has shown.
          if (id === "animated" && browserName === "firefox") {
            continue
          }
          otherHost.forget()
          await page.goto(otherHost.serve(clicks(otherHost.origin)[id]!))
          await page
            .locator(`#${id}`)
            .click({ button, modifiers: key === undefined ? [] : [key] })
          await expect
            .poll(otherHost.asked, `${id}, ${key ?? ""} ${button}`)
            .toContain(id)
        }
      }
      expect(
        await page.evaluate((html) => {
          const links = []
          for (let reading = 0; reading < 3; reading += 1) {
            const read = new DOMParser().parseFromString(html, "text/html")
            links.push(read.links.length)
            html = read.body.innerHTML
          }
          return links
        }, laterLink(otherHost.origin))
      ).toEqual([0, 0, 1])
      await page.goto(otherHost.serve(refresh(otherHost.origin)))
      await expect.poll(otherHost.asked).toContain("refresh")
    }
  )

  for (const { name, site, shown } of [
    {
      name: "does nothing as the preview shows it",
      site: "frontend2",
      shown: true,
    },
    {
      name: "does nothing as the preview shows it like the live site, which cleans nothing",
      site: "angular",
      shown: true,
    },
    {
      name: "does nothing in the frame's document as it is, with the sandbox and the policies alone",
      site: "frontend2",
      shown: false,
    },
  ] as const) {
    isolation(name, async ({ page, context, otherHost }) => {
      const hostile = hostileBody(otherHost.origin)
      const ran = scriptsOf(page)
      const pages: string[] = []
      await answerPage(context, shown ? hostile : "<p>Szöveg</p>")
      const answer = await openAnsweredBody(page)
      // The policy that the frame inherits is the server's own.
      const policy = answer.headers()["content-security-policy"]
      expect(policy).toContain("script-src 'self'")
      expect(policy).toContain("img-src 'self' blob:")
      const before = await page.evaluate(() => {
        document.cookie = "proba=1; path=/"
        localStorage.setItem("proba", "1")
        return {
          address: location.href,
          cookies: document.cookie,
          storage: { ...localStorage },
        }
      })
      context.on("page", (opened) => pages.push(opened.url()))

      await openPreview(page)
      if (site !== "frontend2") {
        await chooseSite(page, site)
        await expectPreviewShown(page, site)
        // Its scripts and the rest are all there.
        expect(await hostileElements(page)).toBeGreaterThan(20)
      }
      if (!shown) {
        await page.evaluate((html) => {
          const frame = document.querySelector<HTMLIFrameElement>(
            "[data-testid=body-preview] iframe"
          )!
          // The admin does not measure a document that it did not make, so
          // the frame gets a height with room for all that is clicked.
          frame.style.height = "2000px"
          const end = frame.srcdoc.lastIndexOf("</div></body>")
          frame.srcdoc =
            frame.srcdoc.slice(0, end) + html + frame.srcdoc.slice(end)
        }, hostile)
      }
      await expect.poll(async () => (await previewState(page)).end).toBe("Vége")
      await page.waitForTimeout(SETTLE_MS)
      if (shown) {
        // None for the keyboard or the context menu to open either.
        expect((await previewState(page)).links).toBe(0)
      }
      for (const id of Object.keys(clicks(otherHost.origin))) {
        for (const click of shown ? CLICKS : CLICKS.slice(0, 1)) {
          await clickInPreview(page, id, click)
          await page.waitForTimeout(SETTLE_MS / 4)
          // Put in as it is, a link to a new window is refused by the
          // sandbox. One that stays in the frame is stopped by the admin's
          // `frame-src`, and Chromium shows its own error page there.
          if (shown || id !== "self") {
            expect(await previewState(page), id).toMatchObject({
              sandbox: "allow-same-origin",
              address: "about:srcdoc",
              end: "Vége",
            })
          }
        }
      }
      await page.waitForTimeout(SETTLE_MS)

      expect(ran, "scripts that ran").toEqual([])
      expect(otherHost.asked(), "requests to the other host").toEqual([])
      expect(pages, "new windows").toEqual([])
      expect(
        await page.evaluate(() => ({
          address: location.href,
          cookies: document.cookie,
          storage: { ...localStorage },
        }))
      ).toEqual(before)
    })
  }

  isolation(
    "does nothing when the live site's step fails on it, and the form goes on",
    async ({ page, context, otherHost }) => {
      const ran = scriptsOf(page)
      await answerPage(context, hostileBody(otherHost.origin) + WITHOUT_ADDRESS)
      await openAnsweredBody(page)
      await openPreview(page)
      await chooseSite(page, "angular")
      await expect(
        page.getByTestId("body-preview").getByRole("status")
      ).toHaveText(
        "Az előnézetet nem sikerült elkészíteni. A szerkesztett tartalom megmaradt, és menthető."
      )
      await expect(
        page.locator("[data-testid=body-preview] iframe")
      ).toHaveCount(0)
      await page.waitForTimeout(SETTLE_MS)
      expect(ran, "scripts that ran").toEqual([])
      expect(otherHost.asked(), "requests to the other host").toEqual([])

      await chooseSite(page, "frontend2")
      await expectPreviewShown(page, "frontend2")
      await page.getByRole("tab", { name: "Szerkesztés", exact: true }).click()
      await expect(
        page.getByRole("textbox", { name: "Tartalom", exact: true })
      ).toHaveAttribute("contenteditable", "true")
    }
  )

  isolation(
    "plays no embedded player, whose page the preview still loads",
    async ({ page, context }) => {
      let loaded = 0
      let played = 0
      await context.route("https://www.youtube-nocookie.com/**", (route) => {
        if (route.request().url().endsWith("/played")) {
          played += 1
          return route.fulfill({ status: 204 })
        }
        loaded += 1
        return route.fulfill({
          contentType: "text/html; charset=utf-8",
          body: '<!DOCTYPE html><title>Lejátszó</title><script>fetch("/played")</script>',
        })
      })
      await answerPage(
        context,
        '<p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ" width="640" height="360" title="Videó" style="aspect-ratio: 16 / 9; height: auto; max-width: 640px; min-height: 200px; width: 100%" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin"></iframe></p>'
      )
      await openAnsweredBody(page)
      // The editor's own frame of it has no sandbox, so this player plays.
      await expect.poll(() => [loaded, played]).toEqual([1, 1])
      await openPreview(page)
      await expect.poll(() => loaded).toBe(2)
      await page.waitForTimeout(SETTLE_MS)
      expect(played).toBe(1)
    }
  )
})

/**
 * The golden bodies (`tests/fixtures/e1/`) of the geometry check: what
 * editor.md §13.7 names, as far as a body of the editor holds it, and every
 * other kind of table and embed. None has a paragraph or a cell without text,
 * nor one that ends in a line break: the editor gives each of those a line to
 * type in, which the site does not have. None has square bullets either, which
 * make the first line of an item 2 px higher in Firefox, but not over the
 * editor's paragraph.
 */
const GOLDEN = [
  "canonical-headings",
  "canonical-nested-ordered-lists",
  "canonical-quote-list",
  "canonical-quote-paragraphs",
  "canonical-aligned-paragraph",
  "table-excel-paste-cell",
  "paste-roosterjs-excel-online-e2e",
  "paste-roosterjs-word-online-table",
  "table-aligned-paragraphs-in-cell",
  "table-aligned-cells",
  "table-border-styles",
  "table-cell-blocks",
  "table-cell-fills",
  "table-header-row",
  "table-merged-cells",
  "table-table-in-quote",
  "table-wrapping-cells",
  "media-image",
  "media-media-between-paragraphs",
  "media-youtube-video",
  "media-padlet-tall",
] as const

/** Items and a quote of one paragraph, and the typed list, of the same list. */
const TIGHT =
  '<ol type="a"><li>egy</li><li>kettő</li></ol><blockquote>Egy bekezdés</blockquote>'

/**
 * The golden bodies among {@link GOLDEN} that the two sites do not show the
 * same: the coming one lets the text of a paragraph in a cell wrap and gives
 * it 21 px below (editor.md §11.4, `td > p` and the paragraphs of a cell).
 */
const NOT_THE_SAME_ON_BOTH: readonly string[] = [
  "table-aligned-paragraphs-in-cell",
  "table-cell-blocks",
]

/**
 * The elements that have the same place and size on both sites; headings,
 * quotes and lists have the type of their site (editor.md §13.7).
 */
const ON_BOTH = ["table", "td", "th", "img", "iframe", "p"] as const

/** One element's name and text, and its place and size. */
interface Box {
  readonly element: string
  readonly x: number
  readonly width: number
  /** `null` for a paragraph with an image, under which the editor has a bar. */
  readonly height: number | null
}

/**
 * Measures the body of one of the surfaces.
 *
 * @param page - the test's page.
 * @param surface - which one: the editor, or the preview as one of the sites.
 * @param from - what `x` is measured from: the left edge of the box around
 *   the body, or its middle, where the text's column is on every surface. The
 *   sites' boxes do not have the same width.
 * @returns the boxes in the order of the document.
 */
const measure = (
  page: Page,
  surface: "editor" | Site,
  from: "left" | "middle" = "left"
) =>
  page.evaluate(
    ({ selector, from }): Box[] => {
      const root =
        selector === null
          ? document.querySelector(".vfg-content")!
          : document
              .querySelector<HTMLIFrameElement>(
                "[data-testid=body-preview] iframe"
              )!
              .contentDocument!.querySelector(selector)!
      const box = root.getBoundingClientRect()
      const origin =
        from === "middle"
          ? box.left + box.width / 2
          : box.left + Number.parseFloat(getComputedStyle(root).paddingLeft)
      return [
        ...root.querySelectorAll(
          ":scope > p, table, td, th, img, iframe, h1, h2, h3, h4, blockquote, ol, ul, li"
        ),
      ]
        .filter(
          (element) =>
            element.closest("[data-vfg-ui]") === null &&
            !element.classList.contains("ProseMirror-separator")
        )
        .map((element) => {
          const { x, width, height } = element.getBoundingClientRect()
          const holdsImage =
            element.localName === "p" && element.querySelector("img") !== null
          return {
            element: holdsImage
              ? "p with an image"
              : `${element.localName} „${element.textContent.slice(0, 30)}”`,
            x: x - origin,
            width,
            height: holdsImage ? null : height,
          }
        })
    },
    { selector: surface === "editor" ? null : SITE_BODY[surface], from }
  )

/**
 * Waits until the images and the fonts of both surfaces' documents are there.
 *
 * @param page - the test's page.
 */
const expectLoaded = (page: Page) =>
  expect
    .poll(() =>
      page.evaluate(() => {
        const frame = document.querySelector<HTMLIFrameElement>(
          "[data-testid=body-preview] iframe"
        )
        const shown = frame === null ? document : frame.contentDocument!
        const images = [
          ...shown.querySelectorAll<HTMLImageElement>(
            '.vfg-content img[src*="/storage/"], .content img'
          ),
        ]
        return {
          images:
            images.length > 0 &&
            images.every((image) => image.complete && image.naturalWidth > 0),
          // The live site's light italic is a third face.
          loading: [...shown.fonts].some(({ status }) => status === "loading"),
          fonts: ["400", "700"].map((weight) =>
            [...shown.fonts].some(
              (font) =>
                /^"?Roboto"?$/.test(font.family) &&
                font.weight === weight &&
                font.status === "loaded"
            )
          ),
        }
      })
    )
    .toEqual({ images: true, loading: false, fonts: [true, true] })

/**
 * Reads golden bodies.
 *
 * @param names - their names in `tests/fixtures/e1/`.
 * @returns their HTML, one after another.
 */
const golden = async (names: readonly string[]) =>
  (
    await Promise.all(
      names.map((name) =>
        readFile(
          new URL(`../../tests/fixtures/e1/${name}.html`, import.meta.url),
          "utf8"
        )
      )
    )
  ).join("")

/**
 * Answers for the images and the embeds of the golden bodies.
 *
 * @param context - the test's browser context.
 */
async function answerMedia(context: BrowserContext): Promise<void> {
  const image = await readFile(imageFixture("gif/still.gif"))
  await context.route("**/storage/**", (route) =>
    route.fulfill({ contentType: "image/gif", body: image })
  )
  await context.route(
    /^https:\/\/(www\.youtube-nocookie|padlet)\.com\//,
    (route) =>
      route.fulfill({
        contentType: "text/html; charset=utf-8",
        body: "<!DOCTYPE html><title>Lejátszó</title>",
      })
  )
}

/**
 * Finds the boxes that are not in the same place or not of the same size.
 *
 * @param one - the boxes of one surface.
 * @param other - those of the other, of the same elements.
 * @returns each pair that differs by more than 1 px.
 */
function differing(one: readonly Box[], other: readonly Box[]) {
  const apart = (a: number | null, b: number | null) =>
    a !== null && b !== null && Math.abs(a - b) > 1
  return one
    .map((box, index) => ({ one: box, other: other[index]! }))
    .filter(
      ({ one, other }) =>
        apart(one.x, other.x) ||
        apart(one.width, other.width) ||
        apart(one.height, other.height)
    )
}

guardedTest.describe("the preview beside the editor", () => {
  for (const { name, size, phone } of [
    { name: "desktop", size: { width: 1280, height: 900 }, phone: false },
    { name: "phone", size: { width: 500, height: 844 }, phone: true },
  ]) {
    guardedTest(
      `has every table, image, embed and paragraph where the editor has it (${name})`,
      async ({ page, context }) => {
        await page.setViewportSize(size)
        await answerMedia(context)
        await answerPage(context, TIGHT + (await golden(GOLDEN)))
        await openAnsweredBody(page)
        if (phone) {
          await page
            .getByRole("button", { name: "Telefonnézet", exact: true })
            .click()
        }
        await expectLoaded(page)
        const editor = await measure(page, "editor")
        await openPreview(page)
        await expectLoaded(page)
        const preview = await measure(page, "frontend2")

        expect(preview.map(({ element }) => element)).toEqual(
          editor.map(({ element }) => element)
        )
        for (const kind of ["table", "td", "th", "img", "iframe", "p", "h2"]) {
          expect(
            editor.some(({ element }) => element.startsWith(`${kind} `)),
            kind
          ).toBe(true)
        }
        expect(
          differing(editor, preview),
          "elements that differ by more than 1 px"
        ).toEqual([])
      }
    )
  }
  guardedTest(
    "has them in the same place on both sites in a desktop window",
    async ({ page, context }) => {
      await answerMedia(context)
      await answerPage(
        context,
        await golden(
          GOLDEN.filter((name) => !NOT_THE_SAME_ON_BOTH.includes(name))
        )
      )
      await openAnsweredBody(page)
      await openPreview(page)
      const boxes: Box[][] = []
      for (const site of ["frontend2", "angular"] as const) {
        await chooseSite(page, site)
        await expectPreviewShown(page, site)
        await expectLoaded(page)
        const shown = await measure(page, site, "middle")
        boxes.push(
          shown.filter(
            ({ element }) =>
              ON_BOTH.some((kind) => element.startsWith(`${kind} `)) &&
              // Only the live site takes an image out of its paragraph, which
              // it leaves empty.
              element !== "p with an image" &&
              element !== "p „”"
          )
        )
      }
      const [coming, live] = boxes as [Box[], Box[]]
      expect(live.map(({ element }) => element)).toEqual(
        coming.map(({ element }) => element)
      )
      for (const kind of ON_BOTH) {
        expect(
          live.some(({ element }) => element.startsWith(`${kind} `)),
          kind
        ).toBe(true)
      }
      expect(
        differing(coming, live),
        "elements that differ by more than 1 px"
      ).toEqual([])
    }
  )
})
