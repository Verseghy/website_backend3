/**
 * Two versions of a body in the history panel, „Előzmények”, in Chromium,
 * Firefox and WebKit (editor.md §12.3), in the built admin under the
 * Content-Security-Policy that the server sends with it (the `engine-*`
 * projects of `playwright.config.ts`).
 *
 * - **What loads.** Nothing is allowed in a version's frame, so its document
 *   has an origin of its own, which no other test of the admin has. Here it
 *   shows the images of `/storage`, from the server's own router, and the
 *   site's styles, and asks for nothing else: no font, no player.
 * - **Isolation.** The hostile body of `hostile-body.ts` does nothing, as the
 *   live site's renderer gives it, which cleans nothing, and put into the
 *   frame as it is, where the sandbox and the two policies stand alone. The
 *   control in `body-preview-engines.spec.ts` shows that every part of it acts
 *   in a page of its own.
 * - **Keyboard.** The Tab key stops once at each frame and leaves it again,
 *   and the arrow keys scroll it. The engines do not agree about a frame that
 *   has nothing to stop at.
 * - **The file.** A server's error in place of the old admin's body does not
 *   take the page away, with what is typed into its form.
 *
 * The API is answered here (`body-preview.ts` says why); `/storage` and the
 * error are the server's. In Chromium, Playwright does not see what such a
 * frame asks for, so the frame's own list of it is read. The flow with a real
 * post is `revision-view.spec.ts`.
 */
import { randomUUID } from "node:crypto"
import { copyFile, mkdir, rm } from "node:fs/promises"
import { fileURLToPath } from "node:url"

import type { BrowserContext, Frame, Page } from "@playwright/test"

import {
  answerPage,
  chooseSite,
  SITE_NAMES,
  type Site,
} from "./body-preview.ts"
import { expect, test as guardedTest } from "./fixtures.ts"
import {
  CLICKS,
  clicks,
  hostileBody,
  isolation,
  scriptsOf,
  SETTLE_MS,
} from "./hostile-body.ts"
import { imageFixture } from "./image-field.ts"

/** Where the page's versions are asked for. */
const REVISIONS = "/api/admin/pages/1/revisions"

/**
 * Answers the API for a page with versions: the first one with the body as the
 * old admin had stored it, the others from the import.
 *
 * @param context - the test's browser context.
 * @param bodies - the display copy of each version's body, the oldest first.
 */
async function answerVersions(
  context: BrowserContext,
  bodies: readonly string[]
): Promise<void> {
  const versions = bodies.map((_, index) => ({
    revision_no: index + 1,
    created_at: "2026-12-01T10:00:00Z",
    reason: index === 0 ? "import_original" : "import",
    actor: { kind: "import" },
  }))
  await answerPage(context, "<p>Szöveg</p>", {
    [`GET ${REVISIONS}`]: {
      data: versions.toReversed(),
      total: versions.length,
    },
    "GET /api/admin/pages/1/activity": { data: [], total: 0 },
    ...Object.fromEntries(
      bodies.map((body, index) => [
        `GET ${REVISIONS}/${String(index + 1)}`,
        {
          revision_no: index + 1,
          fields: [{ name: "content", value: body, purged_ids: [] }],
        },
      ])
    ),
  })
}

/**
 * Opens the panel of the answered page, on its last two versions.
 *
 * @param page - the test's page, whose context {@link answerVersions} serves.
 * @returns the page's answer, with the headers that the server sent.
 */
async function openVersions(page: Page) {
  const answer = await page.goto("/admin/pages/1")
  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  return answer!
}

/**
 * Finds the frame of a version.
 *
 * @param page - the test's page, with the panel open.
 * @param number - the version's number.
 * @param site - the site that it is shown as.
 */
const frameOf = (page: Page, number: number, site: Site = "frontend2") =>
  page.getByTitle(
    `Tartalom, ${String(number)}. változat: ${SITE_NAMES[site]}`,
    {
      exact: true,
    }
  )

/**
 * Waits for a document in a version's frame. A question that is under way when
 * the frame gets its next document ends with an error, as Firefox showed, and
 * `expect.poll` would fail the test with it. Here it is asked again.
 *
 * @param frame - the frame, which may be between two documents.
 * @param isThere - whether the document in it is the one, asked in the frame.
 */
async function waitForDocument(
  frame: Frame,
  isThere: () => boolean
): Promise<void> {
  await expect(async () => {
    expect(await frame.evaluate(isThere)).toBe(true)
  }).toPass()
}

/**
 * The document of a version's frame. The admin cannot reach it, but Playwright
 * can.
 *
 * @param page - the test's page, with the panel open.
 * @param number - the version's number.
 * @param site - the site that it is shown as.
 * @returns the frame, once its document has the body's end.
 */
async function documentOf(
  page: Page,
  number: number,
  site?: Site
): Promise<Frame> {
  const element = await frameOf(page, number, site).elementHandle()
  const frame = (await element!.contentFrame())!
  await waitForDocument(
    frame,
    () => document.getElementById("end")?.textContent === "Vége"
  )
  return frame
}

/** Taller than any frame, with an end that {@link documentOf} waits for. */
const LONG = `${"<p>sor</p>".repeat(80)}<p id="end">Vége</p>`

guardedTest.describe("two versions beside each other", () => {
  const folder = `uploads/e2e-revisions/${randomUUID()}`
  const directory = fileURLToPath(
    new URL(`../../target/media/e2e/public/${folder}/`, import.meta.url)
  )

  guardedTest.beforeAll(async () => {
    await mkdir(directory, { recursive: true })
    for (const name of ["regi.gif", "uj.gif"]) {
      await copyFile(imageFixture("gif/still.gif"), `${directory}${name}`)
    }
  })

  guardedTest.afterAll(() => rm(directory, { recursive: true, force: true }))

  for (const site of ["frontend2", "angular"] as const) {
    guardedTest(
      `show their images and the styles of the site, and load nothing else: ${SITE_NAMES[site]}`,
      async ({ page, context }) => {
        const embed =
          '<p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ" width="320" height="180" title="Videó" allow="autoplay; encrypted-media"></iframe></p>'
        const body = (image: string) =>
          `<h2 id="cím">Cím</h2><p><img src="/storage/${folder}/${image}" alt="Kép"></p>${embed}${LONG}`
        await answerVersions(context, [
          "<p>Legrégebbi</p>",
          body("regi.gif"),
          body("uj.gif"),
        ])
        await openVersions(page)
        if (site !== "frontend2") {
          await chooseSite(page, site)
        }
        for (const [number, image] of [
          [2, "regi.gif"],
          [3, "uj.gif"],
        ] as const) {
          await expect(frameOf(page, number, site)).toHaveAttribute(
            "sandbox",
            ""
          )
          const frame = await documentOf(page, number, site)
          const seen = () =>
            frame.evaluate(() => ({
              origin: self.origin,
              images: [...document.images].map(
                ({ complete, naturalWidth }) => complete && naturalWidth > 0
              ),
              asked: performance
                .getEntriesByType("resource")
                .map(({ name }) => new URL(name).pathname),
              fonts: document.fonts.size,
              embeds: [...document.querySelectorAll("iframe")].map((embed) => [
                embed.getAttribute("src"),
                embed.offsetWidth > 100,
              ]),
              // A rule that both sites have and no browser does.
              family: getComputedStyle(document.getElementById("cím")!)
                .fontFamily,
            }))
          await expect.poll(async () => (await seen()).images).toEqual([true])
          const { family, ...rest } = await seen()
          expect(rest).toEqual({
            origin: "null",
            images: [true],
            asked: [`/storage/${folder}/${image}`],
            fonts: 0,
            embeds: [[null, true]],
          })
          expect(family).toContain("Roboto")
        }
        // Nothing stays of the versions that are not compared any more.
        await page.getByRole("radio", { name: "Előtte: 1. változat" }).click()
        await expect(frameOf(page, 1, site)).toBeVisible()
        await expect(frameOf(page, 2, site)).toHaveCount(0)
        await expect
          .poll(
            () => page.frames().filter((frame) => !frame.isDetached()).length
          )
          // The page, two versions, and what is left of an embed in one.
          .toBe(4)
      }
    )
  }

  guardedTest(
    "are one stop of the Tab key each, which the arrow keys scroll",
    async ({ page, context }) => {
      await answerVersions(context, [LONG, `<p>Új</p>${LONG}`])
      await openVersions(page)
      const [before, after] = [
        await documentOf(page, 1),
        await documentOf(page, 2),
      ]
      await page.getByRole("button", { name: /^Telefon/ }).focus()
      for (const [number, frame] of [
        [1, before],
        [2, after],
      ] as const) {
        await page.keyboard.press("Tab")
        await expect(frameOf(page, number)).toBeFocused()
        await page.keyboard.press("ArrowDown")
        await expect
          .poll(() => frame.evaluate(() => scrollY))
          .toBeGreaterThan(0)
      }
      await page.keyboard.press("Tab")
      await expect(frameOf(page, 2)).not.toBeFocused()
      await expect(page.locator("iframe:focus")).toHaveCount(0)
      await page.keyboard.press("Shift+Tab")
      await expect(frameOf(page, 2)).toBeFocused()
    }
  )
})

isolation.describe("a hostile version", () => {
  // Each test waits a while for things that must not happen.
  isolation.describe.configure({ timeout: 90_000 })
  // The frame is a part of the window's height. In this one it shows all that
  // is clicked at once, so nothing scrolls between two clicks: one that is sent
  // right after a scroll may still land on what was there before.
  isolation.use({ viewport: { width: 1280, height: 2000 } })

  for (const { name, site, shown } of [
    {
      name: "does nothing as the history shows it like the live site, which cleans nothing",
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
      await answerVersions(context, [
        shown ? hostile : '<p id="end">Vége</p>',
        "<p>Új</p>",
      ])
      const answer = await openVersions(page)
      // The policy that the frame inherits is the server's own.
      expect(answer.headers()["content-security-policy"]).toContain(
        "script-src 'self'"
      )
      if (site !== "frontend2") {
        await chooseSite(page, site)
      }
      const element = frameOf(page, 1, site)
      let frame = await documentOf(page, 1, site)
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
      if (!shown) {
        await element.evaluate((frame: HTMLIFrameElement, html) => {
          const end = frame.srcdoc.lastIndexOf('<p id="end">')
          frame.srcdoc = frame.srcdoc.slice(0, end) + html
        }, hostile)
        await waitForDocument(frame, () => document.forms.length > 0)
        frame = await documentOf(page, 1, site)
      }
      // Its scripts and the rest are all there.
      expect(
        await frame.evaluate(
          () =>
            document.querySelectorAll(
              "script, style, link, base, meta[http-equiv=refresh], iframe, object, embed, form, [onerror], [onload], [ontoggle]"
            ).length
        )
      ).toBeGreaterThan(20)
      // The live site puts the images of a body before its text.
      await frame.evaluate(() =>
        document.getElementById("start")!.scrollIntoView()
      )
      await page.waitForTimeout(SETTLE_MS)
      for (const id of Object.keys(clicks(otherHost.origin))) {
        // The sandbox does not stop the browser's own ways to open a link in
        // a new tab, but a link as the history shows it has no address.
        for (const { button, key } of shown ? CLICKS : CLICKS.slice(0, 1)) {
          await element.scrollIntoViewIfNeeded()
          const outer = (await element.boundingBox())!
          const { x, y, there } = await frame.evaluate((id) => {
            const clicked = document.getElementById(id)!
            const box = clicked.getBoundingClientRect()
            const x = box.left + box.width / 2
            const y = box.top + box.height / 2
            return { x, y, there: document.elementFromPoint(x, y) === clicked }
          }, id)
          expect(there, `${id} is seen, and under the mouse`).toBe(true)
          if (key !== undefined) {
            await page.keyboard.down(key)
          }
          await page.mouse.click(outer.x + x, outer.y + y, { button })
          if (key !== undefined) {
            await page.keyboard.up(key)
          }
          await page.waitForTimeout(SETTLE_MS / 4)
          // The last link stays in the frame. The admin's `frame-src` stops
          // it, and Chromium shows its own error page there.
          if (shown || id !== "self") {
            expect(
              await frame.evaluate(
                () => document.getElementById("end")?.textContent
              ),
              id
            ).toBe("Vége")
          }
        }
      }
      await page.waitForTimeout(SETTLE_MS)

      await expect(element).toHaveAttribute("sandbox", "")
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
    "whose file the server refuses leaves the page as it is",
    async ({ page, context }) => {
      await answerVersions(context, ["<p>Régi</p>", "<p>Új</p>"])
      // Nobody is signed in on the server, so this is its own answer.
      const raw = `${REVISIONS}/1/raw`
      await context.route(`**${raw}`, (route) => route.continue())
      await openVersions(page)
      await page.getByRole("textbox", { name: /^Cím/ }).fill("Félbehagyott")
      const address = page.url()
      // Firefox tells the test of a request that failed, and shows its own
      // error page in a new tab; the others tell of a download that failed.
      const failed = Promise.any([
        page
          .waitForEvent("download")
          .then(async (download) => [download.url(), await download.failure()]),
        page
          .waitForEvent("requestfailed")
          .then((request) => [request.url(), request.failure()?.errorText]),
      ])
      await page
        .getByRole("link", {
          name: "Eredeti tartalom letöltése (nem ellenőrzött): 1. változat",
          exact: true,
        })
        .click()
      expect(await failed).toEqual([
        new URL(raw, address).href,
        expect.stringMatching(/./),
      ])
      await page.waitForTimeout(SETTLE_MS)
      expect(page.url()).toBe(address)
      await expect(page.getByRole("textbox", { name: /^Cím/ })).toHaveValue(
        "Félbehagyott"
      )
      await expect(frameOf(page, 1)).toBeVisible()
    }
  )
})
