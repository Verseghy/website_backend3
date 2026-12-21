/**
 * The „Munkatársak” list in a real browser against backend3 (parity COL-01,
 * COL-06's order, SHR-03, SHR-04): the colleagues by name in the Hungarian
 * alphabet without one exact leading „Dr. ” (ADR 0020 §4), each category by
 * the public page's heading (COL-02), a thumbnail that the browser loads from
 * `/storage` on the admin's own host (ADR 0015 §3), a sort by category with
 * the id as the tie-break, and a search by name and by jobs. Every test also
 * passes the CSP and console guard of `fixtures.ts`, which an image that does
 * not load fails. The paging is the label list's (`labels.spec.ts`).
 *
 * It needs the seed account and the seed's colleagues
 * (`seed-colleagues.ts`): `LOCO_ENV=e2e cargo loco db seed` after the server
 * has migrated `backend3_e2e` (the E2E CI job does both). The seed writes no
 * file, so the tests put the one colleague's image into the server's media
 * root themselves, as `authors.spec.ts` does. Each test opens the list
 * already searched for a term that only seeded colleagues hold
 * ({@link openColleagues}), so colleagues that other tests write, and delete
 * for good with their images at the same time, never show.
 */
import { mkdir, rm, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_COLLEAGUE_IMAGE, SEED_COLLEAGUES } from "./seed-colleagues.ts"

/** The folder of the colleagues' images in the E2E server's media root. */
const IMAGES = fileURLToPath(
  new URL("../../target/media/e2e/public/colleagues_images/", import.meta.url)
)

/** A PNG image of one pixel. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64"
)

/**
 * The seeded names in the Hungarian alphabet, „Cu” before „Cs” and „Zú”
 * before „Zs”, with each exact „Dr. ” left out of the order: „Dr. Csiga”
 * sorts as „Csiga” and „Dr. Zsák” as „Zsák”, while „dr. Olló”, whose prefix
 * is not exactly „Dr. ”, sorts under „d”.
 */
const BY_NAME = [
  "Ábra Próba",
  "Cukor Próba",
  "Dr. Csiga Próba",
  "dr. Olló Próba",
  "Őz Próba",
  "Zúgó Próba",
  "Dr. Zsák Próba",
]

/**
 * The name cells of the table's rows, top to bottom.
 *
 * @param page - the test's page.
 * @returns the locator of the second cell of every body row; the first one
 *   has the row's tick box for the bulk delete (ADR 0056).
 */
function nameCells(page: Page): Locator {
  return page.locator("table tbody tr td:nth-child(2)")
}

/**
 * Signs in and opens the colleague list at an address that holds the search
 * for `term`, so that the list is never shown unsearched.
 *
 * Unsearched, as the sidebar's link opens it, its first page holds the
 * colleagues that the other colleague specs write beside this one, some with
 * an image, and delete for good with their images after each test
 * (`written-colleagues.ts`). One deleted between the list's read and the
 * browser's request for its thumbnail answers that request `404`, and the
 * page guard rightly fails the test, as `posts.spec.ts`'s list did beside
 * `post-trash.spec.ts`. The sidebar's link itself is `access.spec.ts`'s.
 *
 * @param page - the test's page.
 * @param term - the search, which the search box then holds; a term that
 *   only seeded colleagues hold.
 * @returns the search box.
 */
async function openColleagues(page: Page, term: string): Promise<Locator> {
  await signIn(page)
  const filter = encodeURIComponent(JSON.stringify({ q: term }))
  await page.goto(`/admin/colleagues?filter=${filter}`)
  await expect(
    page.getByRole("heading", { name: "Munkatársak", exact: true })
  ).toBeVisible()
  const box = page.getByRole("textbox", { name: "Keresés", exact: true })
  await expect(box).toHaveValue(term)
  return box
}

test.describe("the „Munkatársak” list", () => {
  // One worker for the file's tests, so one test's clean-up cannot take the
  // image from another (`fullyParallel` would share them out).
  test.describe.configure({ mode: "default" })

  const image = path.join(IMAGES, SEED_COLLEAGUE_IMAGE)

  test.beforeAll(async () => {
    await mkdir(IMAGES, { recursive: true })
    await writeFile(image, PNG)
  })

  test.afterAll(async () => {
    await rm(image, { force: true })
  })

  test("lists the colleagues by name without a leading „Dr. ”, each category by its heading, with a thumbnail from /storage", async ({
    page,
  }) => {
    await openColleagues(page, "próba")
    await expect(
      nameCells(page),
      "the seed's colleagues: run `LOCO_ENV=e2e cargo loco db seed` first"
    ).toHaveText(BY_NAME)
    expect(BY_NAME.length).toBe(SEED_COLLEAGUES.length)

    // A colleague without jobs or an image, and one with jobs: each
    // category by its heading on the public page, in the cells between the
    // row's tick box and its buttons, the last of which hold the link to the
    // edit form, which the seed account is offered.
    const rows = page.locator("table tbody tr")
    const fields = "td:not(:first-child):not(:last-child)"
    await expect(rows.nth(0).locator(fields)).toHaveText([
      "Ábra Próba",
      "",
      "",
      "Nevelő, oktató munkát közvetlenül segítők",
    ])
    await expect(rows.nth(5).locator(fields)).toHaveText([
      "Zúgó Próba",
      "Portás",
      "",
      "Karbantartók, portások, takarítók",
    ])
    for (const row of [rows.nth(0), rows.nth(5)]) {
      await expect(
        row
          .locator("td:last-child")
          .getByRole("link", { name: "Szerkesztés", exact: true })
      ).toBeVisible()
    }

    const thumbnail = page.getByRole("img", { name: "Dr. Csiga Próba képe" })
    await expect(thumbnail).toHaveAttribute(
      "src",
      `/storage/colleagues_images/${SEED_COLLEAGUE_IMAGE}`
    )
    await expect
      .poll(() =>
        thumbnail.evaluate((image) => (image as HTMLImageElement).naturalWidth)
      )
      .toBe(1)
    // The other seeded colleagues have no image.
    await expect(page.locator("table tbody img")).toHaveCount(1)

    // Z to A by name: the same rule backwards.
    await page.getByRole("button", { name: "Név", exact: true }).click()
    await expect(page).toHaveURL(/[?&]order=DESC(&|$)/)
    await expect(nameCells(page)).toHaveText([...BY_NAME].reverse())
  })

  test("sorts by category in the order of the public headings, with the id as the tie-break (SHR-03)", async ({
    page,
  }) => {
    await openColleagues(page, "próba")
    await expect(nameCells(page)).toHaveText(BY_NAME)
    const header = page.getByRole("button", { name: "Kategória", exact: true })
    // Two share „Vezetőség” and two „Tanárok”; the one seeded later has the
    // higher id and comes first among equals whatever the direction.
    await header.click()
    await expect(page).toHaveURL(/[?&]sort=category(&|$)/)
    await expect(nameCells(page)).toHaveText([
      "dr. Olló Próba",
      "Dr. Csiga Próba",
      "Cukor Próba",
      "Dr. Zsák Próba",
      "Őz Próba",
      "Ábra Próba",
      "Zúgó Próba",
    ])
    await header.click()
    await expect(nameCells(page)).toHaveText([
      "Zúgó Próba",
      "Ábra Próba",
      "Őz Próba",
      "Cukor Próba",
      "Dr. Zsák Próba",
      "dr. Olló Próba",
      "Dr. Csiga Próba",
    ])
  })

  test("searches the names and the jobs without regard to case and accents (SHR-04)", async ({
    page,
  }) => {
    // The jobs: „Igazgató” and „Igazgatóhelyettes”.
    const box = await openColleagues(page, "IGAZGATO")
    await expect(nameCells(page)).toHaveText([
      "Dr. Csiga Próba",
      "dr. Olló Próba",
    ])
    // The names: the search reads the prefix that the order leaves out.
    await box.fill("dr. zsak")
    await expect(nameCells(page)).toHaveText(["Dr. Zsák Próba"])
    await box.fill("zugo proba")
    await expect(nameCells(page)).toHaveText(["Zúgó Próba"])
  })
})
