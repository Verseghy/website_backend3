/**
 * The „Bejegyzések” list in a real browser against backend3 (parity POS-L01
 * to POS-L03): the latest post first and the undated draft last, a thumbnail
 * that the browser loads from `/storage` on the admin's own host (ADR 0015
 * §3), the search by title and by author, the „Piszkozat” filter, and a
 * post's page that a reload opens again at its own address (ADR 0004). Every
 * test also passes the CSP and console guard of `fixtures.ts`, which an
 * image that does not load fails.
 *
 * It needs the seed account and the seed's posts (`seed-posts.ts`):
 * `LOCO_ENV=e2e cargo loco db seed` after the server has migrated
 * `backend3_e2e` (the E2E CI job does both). The seed writes no file, so the
 * tests put the posts' image into the server's media root themselves, as
 * `authors.spec.ts` does. Each test opens the list already searched for a
 * term that only seeded posts hold ({@link openPosts}), so posts that other
 * tests write, and delete for good with their images at the same time, never
 * show.
 */
import { mkdir, rm, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_POST_IMAGE, SEED_POSTS } from "./seed-posts.ts"

/** The shared image's file in the E2E server's media root. */
const IMAGE = path.join(
  fileURLToPath(
    new URL("../../target/media/e2e/public/posts_images/", import.meta.url)
  ),
  SEED_POST_IMAGE
)

/** A PNG image of one pixel. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64"
)

/**
 * The seeded titles in the list's default order: „Esős” and „Őszi” share a
 * day, and „Esős” was seeded later, so its id is higher.
 */
const BY_DATE = [
  "Téli próbahír",
  "Készülő próbahír",
  "Esős próbahír",
  "Őszi próbahír",
  "Keltezetlen próbahír",
]

/**
 * The title cells of the table's rows, top to bottom.
 *
 * @param page - the test's page.
 * @returns the locator of the second cell of every body row: the first one
 *   selects the row (ADR 0056).
 */
function titleCells(page: Page): Locator {
  return page.locator("table tbody tr td:nth-child(2)")
}

/**
 * Signs in and opens the post list at an address that holds the search for
 * `term`, so that the list is never shown unsearched.
 *
 * Unsearched, as the sidebar's link opens it, its first page holds the
 * newest posts: those that the other post specs write beside this one, with
 * an index image each, and delete for good with their images after each
 * test (`written-posts.ts`). One that a test of `post-trash.spec.ts` deletes
 * between the list's read and the browser's request for its thumbnail
 * answers that request `404`, and the page guard rightly fails this test.
 * The sidebar's link itself is `access.spec.ts`'s.
 *
 * @param page - the test's page.
 * @param term - the search, which the search box then holds; a term that
 *   only seeded posts hold.
 * @returns the search box.
 */
async function openPosts(page: Page, term: string): Promise<Locator> {
  await signIn(page)
  const filter = encodeURIComponent(JSON.stringify({ q: term }))
  await page.goto(`/admin/posts?filter=${filter}`)
  await expect(
    page.getByRole("heading", { name: "Bejegyzések", exact: true })
  ).toBeVisible()
  const box = page.getByRole("textbox", { name: "Keresés", exact: true })
  await expect(box).toHaveValue(term)
  return box
}

test.describe("the „Bejegyzések” list", () => {
  // One worker for the file's tests, so one test's clean-up cannot take the
  // image from another (`fullyParallel` would share them out).
  test.describe.configure({ mode: "default" })

  test.beforeAll(async () => {
    await mkdir(path.dirname(IMAGE), { recursive: true })
    await writeFile(IMAGE, PNG)
  })

  test.afterAll(async () => {
    await rm(IMAGE, { force: true })
  })

  test("lists the latest post first and the undated draft last, with thumbnails from /storage", async ({
    page,
  }) => {
    await openPosts(page, "próbahír")
    await expect(
      titleCells(page),
      "the seed's posts: run `LOCO_ENV=e2e cargo loco db seed` first"
    ).toHaveText(BY_DATE)

    const published = SEED_POSTS.filter(([, , , , isPublished]) => isPublished)
    const thumbnails = page.locator("table tbody img")
    await expect(thumbnails).toHaveCount(published.length)
    await expect(thumbnails.first()).toHaveAttribute(
      "src",
      `/storage/posts_images/${SEED_POST_IMAGE}`
    )
    await expect
      .poll(() =>
        thumbnails
          .first()
          .evaluate((image) => (image as HTMLImageElement).naturalWidth)
      )
      .toBe(1)
    await expect(
      page.getByRole("row", { name: "Őszi próbahír" }).getByRole("cell")
    ).toContainText([
      "",
      "Őszi próbahír",
      "#1E88E5",
      "",
      "Csiga szakkör",
      "",
      "2026. 10. 24.",
      "Közzétéve",
    ])
  })

  test("searches the titles and the authors (POS-L01), and filters the drafts (POS-L02)", async ({
    page,
  }) => {
    const box = await openPosts(page, "CSIGA SZAKKOR")
    await expect(titleCells(page)).toHaveText([
      "Esős próbahír",
      "Őszi próbahír",
    ])
    await box.fill("probahir")
    await expect(titleCells(page)).toHaveText(BY_DATE)
    const drafts = page.getByRole("button", { name: "Piszkozat", exact: true })
    await drafts.click()
    await expect(titleCells(page)).toHaveText([
      "Készülő próbahír",
      "Keltezetlen próbahír",
    ])
    await drafts.click()
    await expect(titleCells(page)).toHaveText(BY_DATE)
  })

  test("opens a post's page, which a reload opens again (ADR 0004)", async ({
    page,
  }) => {
    await openPosts(page, "Őszi próbahír")
    await expect(titleCells(page)).toHaveText(["Őszi próbahír"])
    await page.getByRole("link", { name: "Őszi próbahír", exact: true }).click()
    await expect(page).toHaveURL(/\/admin\/posts\/\d+\/show$/)
    const { pathname } = new URL(page.url())
    const response = await page.reload()
    expect(response?.status()).toBe(200)
    await expect(page.getByText("2026. 10. 24.", { exact: true })).toBeVisible()
    await expect(page.getByText("Csiga szakkör", { exact: true })).toBeVisible()
    expect(new URL(page.url()).pathname).toBe(pathname)
  })
})
