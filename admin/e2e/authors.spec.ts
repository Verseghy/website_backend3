/**
 * The „Szerzők” list in a real browser against backend3 (parity AUT-01,
 * SHR-03, SHR-04): the authors by name in the Hungarian alphabet
 * (ADR 0020 §4), a thumbnail that the browser loads from `/storage` on the
 * admin's own host (ADR 0015 §3), a sort by description with the id as the
 * tie-break, and a search by name and by description. Every test also passes
 * the CSP and console guard of `fixtures.ts`, which an image that does not
 * load fails. The paging is the label list's (`labels.spec.ts`).
 *
 * It needs the seed account and the seed's authors (`seed-authors.ts`):
 * `LOCO_ENV=e2e cargo loco db seed` after the server has migrated
 * `backend3_e2e` (the E2E CI job does both). The seed writes no file, so the
 * tests put the one author's image into the server's media root themselves,
 * as `storage.spec.ts` does with its files. Each test opens the list already
 * searched for a term that only seeded authors hold ({@link openAuthors}), so
 * authors that other tests write, and delete for good with their images at
 * the same time, never show.
 */
import { mkdir, rm, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_AUTHORS } from "./seed-authors.ts"

/** The folder of the authors' images in the E2E server's media root. */
const IMAGES = fileURLToPath(
  new URL("../../target/media/e2e/public/authors_images/", import.meta.url)
)

/** A PNG image of one pixel. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64"
)

/** The seeded names in the Hungarian alphabet: „Cu” before „Cs”. */
const BY_NAME = [
  "Ábra szakkör",
  "Cukor szakkör",
  "Csiga szakkör",
  "Olló szakkör",
  "Őz szakkör",
  "Zsák szakkör",
]

/**
 * The name cells of the table's rows, top to bottom.
 *
 * @param page - the test's page.
 * @returns the locator of the second cell of every body row; the first one
 *   has the checkbox.
 */
function nameCells(page: Page): Locator {
  return page.locator("table tbody tr td:nth-child(2)")
}

/**
 * Signs in and opens the author list at an address that holds the search for
 * `term`, so that the list is never shown unsearched.
 *
 * Unsearched, as the sidebar's link opens it, its first page holds the
 * authors that the other author specs write beside this one, some with an
 * image, and delete for good with their images after each test
 * (`written-authors.ts`). One deleted between the list's read and the
 * browser's request for its thumbnail answers that request `404`, and the
 * page guard rightly fails the test, as `posts.spec.ts`'s list did beside
 * `post-trash.spec.ts`. The sidebar's link itself is `access.spec.ts`'s.
 *
 * @param page - the test's page.
 * @param term - the search, which the search box then holds; a term that
 *   only seeded authors hold.
 * @returns the search box.
 */
async function openAuthors(page: Page, term: string): Promise<Locator> {
  await signIn(page)
  const filter = encodeURIComponent(JSON.stringify({ q: term }))
  await page.goto(`/admin/authors?filter=${filter}`)
  await expect(
    page.getByRole("heading", { name: "Szerzők", exact: true })
  ).toBeVisible()
  const box = page.getByRole("textbox", { name: "Keresés", exact: true })
  await expect(box).toHaveValue(term)
  return box
}

test.describe("the „Szerzők” list", () => {
  // One worker for the file's tests, so one test's clean-up cannot take the
  // image from another (`fullyParallel` would share them out).
  test.describe.configure({ mode: "default" })

  const images = SEED_AUTHORS.flatMap(([, , image]) =>
    image === null ? [] : [path.join(IMAGES, image)]
  )

  test.beforeAll(async () => {
    await mkdir(IMAGES, { recursive: true })
    await Promise.all(images.map((file) => writeFile(file, PNG)))
  })

  test.afterAll(async () => {
    await Promise.all(images.map((file) => rm(file, { force: true })))
  })

  test("lists the authors in the Hungarian alphabet, with a thumbnail from /storage", async ({
    page,
  }) => {
    await openAuthors(page, "szakkör")
    await expect(
      nameCells(page),
      "the seed's authors: run `LOCO_ENV=e2e cargo loco db seed` first"
    ).toHaveText(BY_NAME)

    const thumbnail = page.getByRole("img", { name: "Ábra szakkör képe" })
    await expect(thumbnail).toHaveAttribute(
      "src",
      "/storage/authors_images/0123456789abcdef0123456789abcdef.png"
    )
    await expect
      .poll(() =>
        thumbnail.evaluate((image) => (image as HTMLImageElement).naturalWidth)
      )
      .toBe(1)
    // The other seeded authors have no image.
    await expect(page.locator("table tbody img")).toHaveCount(1)
  })

  test("sorts by the description, with the id as the tie-break (SHR-03)", async ({
    page,
  }) => {
    // Only the three authors with a description match.
    await openAuthors(page, "kitalált")
    await expect(nameCells(page)).toHaveText([
      "Cukor szakkör",
      "Csiga szakkör",
      "Őz szakkör",
    ])
    const header = page.getByRole("button", {
      name: "Rövid leírás",
      exact: true,
    })
    // „Cukor szakkör” is seeded after „Csiga szakkör”, so its id is higher,
    // and it comes first among equals whatever the direction.
    await header.click()
    await expect(page).toHaveURL(/[?&]sort=description(&|$)/)
    await expect(nameCells(page)).toHaveText([
      "Cukor szakkör",
      "Csiga szakkör",
      "Őz szakkör",
    ])
    await header.click()
    await expect(nameCells(page)).toHaveText([
      "Őz szakkör",
      "Cukor szakkör",
      "Csiga szakkör",
    ])
  })

  test("searches the names and the descriptions without regard to case and accents (SHR-04)", async ({
    page,
  }) => {
    const box = await openAuthors(page, "ZSAK SZAKKOR")
    await expect(nameCells(page)).toHaveText(["Zsák szakkör"])
    await box.fill("kitalalt OREG")
    await expect(nameCells(page)).toHaveText(["Őz szakkör"])
  })
})
