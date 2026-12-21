/**
 * Two tabs that edit one post, in a real browser against backend3 (ADR 0064;
 * research: DECISIONS R49 (D211)): the save of the tab that read the post
 * before the other tab saved it is refused with `409 record_changed`, keeps
 * what was typed in it and says so in Hungarian. „Mentés így is” then saves it
 * over the newer version on purpose, and „Újabb változat betöltése” puts the
 * stored version into the form instead, after which a save goes through.
 *
 * Each test writes its draft through the API, which the post form's own tests
 * cover (`post-forms.spec.ts`), so that the two tabs are all it drives. It
 * needs the seed account. Each test deletes its drafts for good afterwards
 * (`written-posts.ts`); their titles hold none of the terms that
 * `posts.spec.ts` searches for. A tab whose form shows a version that it did
 * not save itself (a save over another one's that sent no body, or the newer
 * version that it loads) reads that version's body, so a test waits for that
 * read before it goes on: its save is based on the body that it read, and a
 * read still under way after the cleanup would answer `404`.
 */
import { randomUUID } from "node:crypto"
import { readFile } from "node:fs/promises"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { purgePosts } from "./written-posts.ts"

/** The refusal that the first tab provokes in each test. */
test.use({
  expectedHttpErrors: [
    [{ status: 409, path: /^\/api\/admin\/posts\/\d+$/ }],
    { scope: "test" },
  ],
})

test.beforeAll(createMediaRoot)

/** The ids of the drafts that the running test has written. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePosts(page, ids)
})

/**
 * The text inputs of the post form's first tab.
 *
 * @param page - a tab with a post form.
 * @returns the title and the short description.
 */
function inputs(page: Page) {
  return {
    title: page.getByRole("textbox", { name: /^Cím/ }),
    description: page.getByRole("textbox", { name: /^Rövid leírás/ }),
  }
}

/**
 * Whether an answer is the one of a post's `PUT`.
 *
 * @param response - an answer that the page received.
 * @returns `true` for the answer of a save of a post.
 */
function isPostSave(response: {
  url(): string
  request(): { method(): string }
}): boolean {
  return (
    /^\/api\/admin\/posts\/\d+$/.test(new URL(response.url()).pathname) &&
    response.request().method() === "PUT"
  )
}

/**
 * Whether an answer is the one of the page's read of a post's body.
 *
 * @param response - an answer that the page received.
 * @returns `true` for the answer of a `GET` of a post's body.
 */
function isBodyRead(response: {
  url(): string
  request(): { method(): string }
}): boolean {
  return (
    /^\/api\/admin\/posts\/\d+\/content$/.test(
      new URL(response.url()).pathname
    ) && response.request().method() === "GET"
  )
}

/**
 * Writes a draft through the API with the page's session. A new post brings
 * its index image with it (POS-H13).
 *
 * @param page - the signed-in page.
 * @param title - the draft's title.
 * @returns the address of the draft's edit page.
 */
async function writeDraft(page: Page, title: string): Promise<string> {
  const fields = {
    title,
    description: null,
    date: "2026-12-01",
    label_ids: [],
    author_id: null,
    color: "#1E88E5",
    featured: false,
    published: false,
  }
  const buffer = await readFile(imageFixture("gif/still.gif"))
  const answer = await page.request.fetch("/api/admin/posts", {
    method: "POST",
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    multipart: {
      fields: JSON.stringify(fields),
      file: { name: "kep.gif", mimeType: "image/gif", buffer },
    },
  })
  expect(answer.status(), "the draft's create").toBe(201)
  const { id } = (await answer.json()) as { id: number }
  written.push(id)
  return `/admin/posts/${id}`
}

/**
 * Presses a save button with the keyboard and waits for the server's answer
 * to the post's `PUT`.
 *
 * @param page - a tab with a post's edit form.
 * @returns the answer's status and body, and the body that was sent.
 */
async function save(page: Page) {
  const answer = page.waitForResponse(isPostSave)
  await page
    .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
    .press("Enter")
  const response = await answer
  return {
    status: response.status(),
    body: (await response.json()) as Record<string, unknown>,
    sent: response.request().postDataJSON() as Record<string, unknown>,
  }
}

/**
 * Opens a new draft in two tabs of one browser, signed in with the same
 * session; the second tab saves the draft while the first holds a typed
 * description, whose save the server then refuses.
 *
 * The second tab fails the test on a console error or an uncaught exception,
 * as the guard of `fixtures.ts` does for the first.
 *
 * @param page - the test's page, which becomes the first tab.
 * @returns the draft's title as the second tab saved it, the first tab's
 *   inputs, the notice of the refusal, the second tab, and the problems that
 *   the second tab reported.
 */
async function refusedInTheFirstTab(page: Page) {
  const unique = `E2E két lap ${randomUUID().slice(0, 8)}`
  await signIn(page)
  const address = await writeDraft(page, unique)
  await page.goto(address)
  const first = inputs(page)
  await expect(first.title).toHaveValue(unique)

  const tab = await page.context().newPage()
  const problems: string[] = []
  tab.on("console", (message) => {
    if (message.type() === "error") {
      problems.push(`console.error: ${message.text()}`)
    }
  })
  tab.on("pageerror", (error) => {
    problems.push(`uncaught exception: ${error.message}`)
  })
  await tab.goto(address)
  const second = inputs(tab)
  await expect(second.title).toHaveValue(unique)

  // The first tab types; the second saves first.
  await first.description.fill("Az első lap szövege")
  const saved = `${unique} második`
  await second.title.fill(saved)
  expect((await save(tab)).status).toBe(200)

  // The first tab read the draft before that save.
  expect(await save(page)).toMatchObject({
    status: 409,
    body: { error: "record_changed", field: null },
  })
  const notice = page.getByTestId("stale-save")
  await expect(notice).toBeVisible()
  await expect(notice).toContainText(
    "Ezt az elemet azóta, hogy megnyitottad, máshol is elmentették"
  )
  await expect(notice).toBeFocused()
  // What the first tab typed, and what it read, are still there.
  await expect(first.description).toHaveValue("Az első lap szövege")
  await expect(first.title).toHaveValue(unique)
  return { saved, first, notice, tab, problems }
}

test.describe("two tabs that edit one post", () => {
  test("refuse the older tab's save, which keeps its text and saves it on purpose", async ({
    page,
  }) => {
    const { first, notice, tab, problems } = await refusedInTheFirstTab(page)
    try {
      // „Mentés így is”: the first tab's values replace the second tab's save.
      const overwritten = page.waitForResponse(isPostSave)
      // It sends no body and keeps the second tab's, which the first tab
      // reads then.
      const reread = page.waitForResponse(isBodyRead)
      await notice
        .getByRole("button", { name: "Mentés így is", exact: true })
        .click()
      const answer = await overwritten
      expect(answer.status()).toBe(200)
      expect(answer.request().postDataJSON()).toMatchObject({
        description: "Az első lap szövege",
        overwrite: true,
      })
      await expect(notice).toBeHidden()
      await expect(first.description).toHaveValue("Az első lap szövege")
      expect((await reread).status()).toBe(200)

      // The second tab reads the draft again, which now holds the first
      // tab's values, and its next save goes through.
      await tab.reload()
      const second = inputs(tab)
      await expect(second.description).toHaveValue("Az első lap szövege")
      await second.description.fill("A második lap újra")
      expect((await save(tab)).status).toBe(200)
      expect(problems).toEqual([])
    } finally {
      await tab.close()
    }
  })

  test("refuse the older tab's save, which loads the newer version and then saves", async ({
    page,
  }) => {
    const { saved, first, notice, tab, problems } =
      await refusedInTheFirstTab(page)
    try {
      // „Újabb változat betöltése”: the stored version, in the place of what
      // the first tab typed.
      const loaded = page.waitForResponse(isBodyRead)
      await notice
        .getByRole("button", { name: "Újabb változat betöltése", exact: true })
        .click()
      await expect(notice).toBeHidden()
      await expect(first.title).toHaveValue(saved)
      await expect(first.description).toHaveValue("")
      // The editor reads that version's body, which the save keeps.
      expect((await loaded).status()).toBe(200)

      // The next save is based on that version, and goes through.
      await first.description.fill("A betöltött változat után")
      const next = await save(page)
      expect(next.status).toBe(200)
      expect(next.sent).not.toHaveProperty("overwrite")
      expect(next.body).toMatchObject({
        title: saved,
        description: "A betöltött változat után",
      })
      expect(problems).toEqual([])
    } finally {
      await tab.close()
    }
  })
})
