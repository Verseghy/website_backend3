/**
 * The notices at the bottom of the screen and a form's toolbar, in a real
 * browser against backend3: in a 1280 × 720 window a page's edit form is
 * longer than the window, so its toolbar sticks to the bottom of the
 * screen, and the notice of a save stood over „Mentés és új”, „Mentés és
 * szerkesztés” and „Mentés és vissza” for as long as it was open. The
 * notices now stand above the toolbar while it sticks there, or while its
 * bottom edge comes close to them (`src/components/notification-clearance/`,
 * the kit's `FormToolbar`), so every button of the toolbar stays in reach
 * of the pointer while a notice is open, also with the pointer resting on
 * the notice, which spreads the stack.
 *
 * A shorter form's toolbar does not stick there, but the messages of a
 * refused save push it down under the notice of that same save, without a
 * scroll: the Diáktoll create form does so in this window.
 *
 * The toolbar of a list's selected rows is tested in
 * `notices-above-toolbar.spec.ts`.
 *
 * It needs the seed account, an admin. The first test writes a page
 * (`written-pages.ts`), which it deletes for good after the test; the second
 * saves nothing.
 */
import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { noticeWith } from "./sonner-notices.ts"
import { expectPageFormRead, purgePages, writtenPage } from "./written-pages.ts"

/** The ids of the pages that the running test has created. */
let writtenPages: number[] = []

test.afterEach(async ({ page }) => {
  const ids = writtenPages
  writtenPages = []
  await purgePages(page, ids)
})

/** The window of the report: a laptop's 1280 × 720. */
const WINDOW = { width: 1280, height: 720 }

/** The buttons of the form's toolbar. */
const BUTTONS = [
  "Mégse",
  "Mentés és új",
  "Mentés és szerkesztés",
  "Mentés és vissza",
] as const

/**
 * Creates a published page through the admin API, which goes for good after
 * the test.
 *
 * @param page - the signed-in page.
 * @returns the page's id and title.
 */
async function createPage(page: Page): Promise<{ id: number; title: string }> {
  const { title } = writtenPage("E2E űrlap eszköztár")
  const response = await page.request.post("/api/admin/pages", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: {
      title,
      slug: null,
      internal_note: null,
      seo_description: null,
      published: true,
    },
  })
  expect(response.status()).toBe(201)
  const { id } = (await response.json()) as { id: number }
  writtenPages.push(id)
  return { id, title }
}

/**
 * Checks that the pointer reaches every button of the toolbar: the topmost
 * element at the middle of each is the button or inside it, not a notice.
 *
 * @param toolbar - the form's toolbar.
 */
async function expectButtonsInReach(toolbar: Locator) {
  for (const name of BUTTONS) {
    const button = toolbar.getByRole("button", { name, exact: true })
    await expect(button).toBeInViewport()
    const box = await button.boundingBox()
    expect(box, name).not.toBeNull()
    if (box === null) {
      return
    }
    const reached = await button.evaluate(
      (element, point) =>
        element.contains(
          element.ownerDocument.elementFromPoint(point.x, point.y)
        ),
      { x: box.x + box.width / 2, y: box.y + box.height / 2 }
    )
    expect(reached, `the pointer reaches „${name}”`).toBe(true)
  }
}

/**
 * Saves the form with „Mentés és szerkesztés”, clicked with the pointer, and
 * waits for the server's answer.
 *
 * @param page - the test's page.
 * @param toolbar - the form's toolbar.
 * @param id - the edited page's id.
 */
async function save(page: Page, toolbar: Locator, id: number) {
  const saved = page.waitForResponse(
    (response) =>
      response.request().method() === "PUT" &&
      new URL(response.url()).pathname === `/api/admin/pages/${String(id)}`
  )
  await toolbar.getByRole("button", { name: "Mentés és szerkesztés" }).click()
  expect((await saved).status()).toBe(200)
}

/**
 * The distance of the toolbar's top edge and of the notice's bottom edge
 * from the top of the screen.
 *
 * @param toolbar - the form's toolbar.
 * @param notice - the open notice.
 * @returns both edges.
 */
async function edges(toolbar: Locator, notice: Locator) {
  const bar = await toolbar.boundingBox()
  const shown = await notice.boundingBox()
  return {
    barTop: bar?.y ?? Number.NaN,
    barBottom: (bar?.y ?? Number.NaN) + (bar?.height ?? Number.NaN),
    noticeBottom: (shown?.y ?? Number.NaN) + (shown?.height ?? Number.NaN),
  }
}

test("a save's notice stands above the form's toolbar in a 720-pixel-high window", async ({
  page,
}) => {
  await page.setViewportSize(WINDOW)
  await signIn(page)
  const { id, title } = await createPage(page)
  await page.goto(`/admin/pages/${String(id)}`)
  await expectPageFormRead(page)
  const titleInput = page.getByRole("textbox", { name: /^Cím/ })
  await expect(titleInput).toHaveValue(title)

  // The form is longer than the window: the toolbar sticks to its bottom.
  const toolbar = page.getByRole("toolbar").filter({
    has: page.getByRole("button", { name: "Mentés és szerkesztés" }),
  })
  await expect
    .poll(async () => (await edges(toolbar, toolbar)).barBottom)
    .toBe(WINDOW.height)

  await titleInput.fill(`${title} módosítva`)
  await save(page, toolbar, id)
  const notice = noticeWith(page, "Módosítva")
  await expect(notice).toBeVisible()
  // The pointer rests on the notice, which spreads the stack.
  await notice.hover()

  await expect
    .poll(async () => {
      const { barTop, noticeBottom } = await edges(toolbar, notice)
      return noticeBottom <= barTop
    })
    .toBe(true)
  await expectButtonsInReach(toolbar)

  // At the end of the page the toolbar stands in it, near the notices: they
  // stay above it.
  await page.evaluate(() => {
    window.scrollTo(0, document.documentElement.scrollHeight)
  })
  await expect
    .poll(async () => {
      const { barTop, noticeBottom } = await edges(toolbar, notice)
      return noticeBottom <= barTop
    })
    .toBe(true)
  await expectButtonsInReach(toolbar)

  // The pointer leaves the notice for a button, which it reaches.
  await titleInput.fill(`${title} újra`)
  await save(page, toolbar, id)
  await expect(titleInput).toHaveValue(`${title} újra`)
  await expectPageFormRead(page)
})

test("a refused save's notice stands above a toolbar that the refusal's messages pushed down", async ({
  page,
}) => {
  await page.setViewportSize(WINDOW)
  await signIn(page)
  await page.goto("/admin/diaktoll_issues/create")
  const title = page.getByRole("textbox", { name: /^Cím/ })
  await expect(title).toBeVisible()
  const toolbar = page.getByRole("toolbar").filter({
    has: page.getByRole("button", { name: "Mentés és szerkesztés" }),
  })
  await expect(
    toolbar.getByRole("button", { name: "Mentés és szerkesztés" })
  ).toBeVisible()
  const before = await edges(toolbar, toolbar)

  // The empty form is refused before a request; the messages under the
  // required fields make it higher.
  await toolbar.getByRole("button", { name: "Mentés és szerkesztés" }).click()
  await expect(title).toHaveAttribute("aria-invalid", "true")
  const notice = noticeWith(page, "Az űrlap hibás")
  await expect(notice).toBeVisible()
  await expect
    .poll(async () => (await edges(toolbar, notice)).barTop)
    .toBeGreaterThan(before.barTop)
  // The pointer rests on the notice, which spreads the stack.
  await notice.hover()

  await expect
    .poll(async () => {
      const { barTop, noticeBottom } = await edges(toolbar, notice)
      return noticeBottom <= barTop
    })
    .toBe(true)
  await expectButtonsInReach(toolbar)
  await expect(notice).toBeVisible()
})
