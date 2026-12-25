/**
 * An edit form whose save leads to another page, in a real browser against
 * backend3 (parity SHR-06; research: DECISIONS R89 (D406)): from the press
 * until the next page is there the inputs and the body editor take nothing,
 * and the record is saved once.
 *
 * The answer to the save is held back, so no test depends on how fast the
 * server or the next page is. `src/resources/SaveOnce*.test.tsx` test every way
 * to save and to type; these two show the whole path, with the version that
 * the server stores, its history, and a refusal of its own.
 *
 * Each test writes a draft through the API and deletes it for good afterwards
 * (`written-posts.ts`). It needs the seed account.
 */
import type { Page } from "@playwright/test"

import { openBody } from "./body-editor.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot } from "./image-field.ts"
import { createDraft, expectPostFormRead, purgePosts } from "./written-posts.ts"

test.beforeAll(createMediaRoot)

/** The ids of the drafts that the running test has written. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePosts(page, ids)
})

/** The path of one post in the admin API. */
const POST = /^\/api\/admin\/posts\/\d+$/

/**
 * Keeps the server's answers to the saves of a post back.
 *
 * @param page - the test's page.
 * @returns the bodies of the saves so far, and what lets the answers go.
 */
async function holdSaves(page: Page) {
  const saves: unknown[] = []
  let letGo: () => void = () => undefined
  const released = new Promise<void>((resolve) => {
    letGo = resolve
  })
  await page.route(
    ({ pathname }) => POST.test(pathname),
    async (route) => {
      if (route.request().method() !== "PUT") {
        await route.fallback()
        return
      }
      saves.push(route.request().postDataJSON())
      const response = await route.fetch()
      await released
      await route.fulfill({ response })
    }
  )
  return { saves, letGo }
}

/**
 * Opens a new draft's edit page.
 *
 * @param page - the test's page.
 * @returns the draft's path in the API, its title's input, and a save button
 *   that leads away.
 */
async function openDraft(page: Page) {
  await signIn(page)
  const id = await createDraft(page)
  written.push(id)
  await page.goto(`/admin/posts/${id}`)
  await expectPostFormRead(page)
  return {
    api: `/api/admin/posts/${id}`,
    title: page.getByRole("textbox", { name: /^Cím/ }),
    // Not „Mentés és vissza”: the list shows the seeded posts' images, which
    // only `posts.spec.ts` writes, for as long as it runs.
    save: page.getByRole("button", { name: "Mentés és új", exact: true }),
  }
}

/**
 * Waits for the page that „Mentés és új” leads to.
 *
 * @param page - the test's page.
 */
async function expectNewForm(page: Page): Promise<void> {
  await expect(page).toHaveURL(/\/admin\/posts\/create$/)
  await expect(
    page.getByRole("heading", { name: / létrehozása$/ })
  ).toBeVisible()
}

test.describe("an edit form whose save leads away", () => {
  test("takes nothing after the press, in the body neither, and is saved once", async ({
    page,
  }) => {
    const { api, save } = await openDraft(page)
    const body = await openBody(page)
    await body.click()
    await page.keyboard.type("Az udvar tavasszal")
    const { saves, letGo } = await holdSaves(page)

    await save.click()
    await expect.poll(() => saves.length).toBe(1)
    await expect(save).toBeDisabled()

    await body.click()
    await expect(body).toBeFocused()
    await page.keyboard.type(" elveszne")
    await page.keyboard.press("Enter")
    await page.keyboard.press("ControlOrMeta+z")
    await page
      .getByRole("button", { name: "2. szintű címsor", exact: true })
      .click()
    await expect(body).toHaveText("Az udvar tavasszal")
    await expect(body.locator("h2")).toHaveCount(0)
    await expect(save).toBeDisabled()

    letGo()
    await expectNewForm(page)
    expect(saves).toHaveLength(1)
    const stored = await page.request.get(`${api}/content`)
    expect(await stored.json()).toMatchObject({
      content: "<p>Az udvar tavasszal</p>",
    })
    const revisions = await page.request.get(`${api}/revisions`)
    // The create's and the save's.
    expect(await revisions.json()).toMatchObject({ total: 2 })
  })

  test.describe("that the server refuses", () => {
    test.use({
      expectedHttpErrors: [[{ status: 422, path: POST }], { scope: "test" }],
    })

    test("takes the next key where the cursor was, and keeps what was typed before", async ({
      page,
    }) => {
      const { title, save } = await openDraft(page)
      // One letter more than a title may have.
      const long = "a".repeat(256)
      await title.fill(long)
      const { saves, letGo } = await holdSaves(page)
      await title.press("Enter")
      await expect.poll(() => saves.length).toBe(1)
      await page.keyboard.type("elveszne")
      await expect(title).toHaveValue(long)

      letGo()
      await expect(save).toBeEnabled()
      await expect(title).toHaveAttribute("aria-invalid", "true")
      await expect(title).toBeFocused()
      await page.keyboard.press("Backspace")
      await expect(title).toHaveValue(long.slice(1))
      await save.click()
      await expectNewForm(page)
      expect(saves).toHaveLength(2)
    })
  })
})
