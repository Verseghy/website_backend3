/**
 * The body editor's surface in the admin's own layout (editor.md §4.5,
 * "Surface width", §11.3, "The box"), on the post form and on the page form:
 * the content is 960 px wide, as on website_frontend2, beside the open
 * sidebar and beside a collapsed one; a window that is too narrow for both
 * starts with the sidebar collapsed, which is undone when the editor goes
 * away; „Telefonnézet” shows the phone's width; and the dark theme leaves the
 * page white. The guard of `fixtures.ts` also proves that the CSP lets the
 * self-hosted Roboto in. The content's own styles are measured in three
 * engines by `EditingSurface.browser.test.tsx`.
 *
 * It needs the seed account. The post and the page are created through the
 * API and deleted for good after the test.
 */
import type { Page } from "@playwright/test"

import { openBody } from "./body-editor.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot } from "./image-field.ts"
import { createHiddenPage, purgePages } from "./written-pages.ts"
import { createDraft, purgePosts } from "./written-posts.ts"

/** The two forms that have the body editor. */
const FORMS = [
  {
    name: "post",
    path: "posts",
    create: createDraft,
    purge: purgePosts,
  },
  {
    name: "page",
    path: "pages",
    create: (page: Page) => createHiddenPage(page, "E2E szerkesztőfelület"),
    purge: purgePages,
  },
] as const

/** What the running test has created, and how it goes for good. */
let written:
  | { readonly purge: typeof purgePosts; readonly ids: readonly number[] }
  | undefined

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const created = written
  written = undefined
  await created?.purge(page, created.ids)
})

/** The sidebar's state, `expanded` or `collapsed`. */
const sidebar = (page: Page) =>
  page.locator('[data-slot="sidebar"][data-state]')

/**
 * Waits until the sidebar stands still. It slides open and shut, and moves the
 * editor's toolbar with it, so a click on a toolbar button before that can
 * meet the place that the button has just left. A slide that another one
 * replaces rejects its `finished`, hence `allSettled`.
 */
const sidebarAtRest = (page: Page) =>
  sidebar(page).evaluate(async (element) => {
    const running = element.getAnimations({ subtree: true })
    await Promise.allSettled(running.map(({ finished }) => finished))
  })

/** The part of the page that scrolls the surface sideways. */
const container = (page: Page) => page.getByTestId("editing-surface")

/** Whether the document itself scrolls sideways. */
const pageScrolls = (page: Page) =>
  page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth)

for (const { name, path, create, purge } of FORMS) {
  test.describe(`the body editor's surface on the ${name} form`, () => {
    /** Opens the edit page of a new record of this kind. */
    async function openForm(page: Page): Promise<void> {
      await signIn(page)
      const id = await create(page)
      written = { purge, ids: [id] }
      await page.goto(`/admin/${path}/${String(id)}`)
    }

    test("is 960 px wide in a 1280 px window, beside the sidebar and without it", async ({
      page,
    }) => {
      await page.setViewportSize({ width: 1280, height: 800 })
      await openForm(page)
      const form = page.locator("form:has([role=tablist])")
      const formWidth = async () => (await form.boundingBox())?.width
      const column = await formWidth()
      expect(column).toBeLessThanOrEqual(576)

      const body = await openBody(page)
      await expect(sidebar(page)).toHaveAttribute("data-state", "expanded")
      expect((await body.boundingBox())?.width).toBe(960)
      const room = () => container(page).evaluate((box) => box.clientWidth)
      expect(await room()).toBeGreaterThanOrEqual(960)

      const button = page.getByRole("button", {
        name: "Teljes szélesség",
        exact: true,
      })
      await expect(button).toHaveAttribute("aria-pressed", "false")
      await button.click()
      await expect(button).toHaveAttribute("aria-pressed", "true")
      await expect(sidebar(page)).toHaveAttribute("data-state", "collapsed")
      await sidebarAtRest(page)
      expect((await body.boundingBox())?.width).toBe(960)
      expect(await pageScrolls(page)).toBe(false)
      await button.click()
      await expect(sidebar(page)).toHaveAttribute("data-state", "expanded")

      // The other tabs keep the width of a column of inputs.
      await page
        .getByRole("tab", { name: "Tulajdonságok", exact: true })
        .click()
      await expect.poll(formWidth).toBe(column)
    })

    test("starts with the sidebar collapsed in a narrow window, and brings it back", async ({
      page,
    }) => {
      await page.setViewportSize({ width: 1000, height: 800 })
      await openForm(page)
      await expect(
        page.getByRole("tab", { name: "Tartalom", exact: true })
      ).toBeVisible()
      await expect(sidebar(page)).toHaveAttribute("data-state", "expanded")

      const body = await openBody(page)
      await expect(sidebar(page)).toHaveAttribute("data-state", "collapsed")
      expect((await body.boundingBox())?.width).toBe(960)
      // What does not fit scrolls inside the editor, and the page does not.
      expect(
        await container(page).evaluate(
          (box) => box.scrollWidth > box.clientWidth
        )
      ).toBe(true)
      expect(await pageScrolls(page)).toBe(false)

      await page.goBack()
      await expect(container(page)).toHaveCount(0)
      await expect(sidebar(page)).toHaveAttribute("data-state", "expanded")
    })

    test("shows the phone's width, and stays white in the dark theme", async ({
      page,
    }) => {
      await page.emulateMedia({ colorScheme: "dark" })
      await openForm(page)
      await expect(page.locator("html")).toHaveClass(/dark/)
      const body = await openBody(page)
      await body.click()
      await page.keyboard.type("Árvíztűrő tükörfúrógép")
      await expect(body).toHaveCSS("background-color", "rgb(255, 255, 255)")
      await expect(body).toHaveCSS("color", "rgb(32, 33, 36)")
      await expect(body).toHaveCSS("font-size", "18px")
      // The admin's own Roboto is in use: loaded, from the admin's address.
      await expect
        .poll(() =>
          page.evaluate(() =>
            [...document.fonts].some(
              ({ family, status }) =>
                /^"?Roboto"?$/.test(family) && status === "loaded"
            )
          )
        )
        .toBe(true)

      await page
        .getByRole("button", { name: "Telefonnézet", exact: true })
        .click()
      await expect(body).toHaveCSS("font-size", "16px")
      expect((await body.boundingBox())?.width).toBe(500)
    })
  })
}
