/**
 * The „Oldalak” list in a real browser against backend3 (parity PAGE-01;
 * ADR 0018 §2.3, §2.5): the newest page first with the slug that the server
 * made from its title, a sort by title in the Hungarian alphabet (ADR 0020
 * §4), the search by title, internal note and slug, the state filter, and a
 * sort clicked just before the list searches.
 * Every test also passes the CSP and console guard of `fixtures.ts`. The
 * paging is the label list's (`labels.spec.ts`).
 *
 * It needs the seed account and the seed's pages (`seed-pages.ts`):
 * `LOCO_ENV=e2e cargo loco db seed` after the server has migrated
 * `backend3_e2e` (the E2E CI job does both). Each test searches for a term
 * that only seeded pages hold, so pages that another test writes do not
 * show.
 */
import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_PAGES } from "./seed-pages.ts"

/** The seeded pages in the list's default order: the last one seeded first. */
const NEWEST_FIRST = [...SEED_PAGES].reverse()

/**
 * One column's cells of the table's rows, top to bottom.
 *
 * @param page - the test's page.
 * @param column - the column, from 1: the title is the second, as the first
 *   has the row's checkbox.
 * @returns the locator of that cell of every body row.
 */
function cells(page: Page, column: number): Locator {
  return page.locator(`table tbody tr td:nth-child(${String(column)})`)
}

/**
 * The title cells of the table's rows, top to bottom.
 *
 * @param page - the test's page.
 * @returns the locator of the title cell of every body row.
 */
function titleCells(page: Page): Locator {
  return cells(page, 2)
}

/**
 * Signs in and opens the page list from the sidebar, searched for `term`.
 *
 * @param page - the test's page.
 * @param term - what to type into the search box.
 * @returns the search box.
 */
async function openPages(page: Page, term: string): Promise<Locator> {
  await signIn(page)
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name: "Oldalak", exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "Oldalak", exact: true })
  ).toBeVisible()
  const box = page.getByRole("textbox", { name: "Keresés", exact: true })
  await box.fill(term)
  return box
}

test.describe("the „Oldalak” list", () => {
  test("lists the newest page first with its slug, and sorts the titles in the Hungarian alphabet", async ({
    page,
  }) => {
    await openPages(page, "próbaoldal")
    await expect(
      titleCells(page),
      "the seed's pages: run `LOCO_ENV=e2e cargo loco db seed` first"
    ).toHaveText(NEWEST_FIRST.map(([title]) => title))
    await expect(cells(page, 3)).toHaveText(
      NEWEST_FIRST.map(([, slug]) => slug)
    )
    await expect(cells(page, 4)).toHaveText(
      NEWEST_FIRST.map(([, , , published]) =>
        published ? "Közzétéve" : "Rejtett"
      )
    )
    // The seed's own time, as `2026. 10. 24. 14:05`.
    await expect(
      // „Menüpont” comes before it, which `menu-items.spec.ts` changes for
      // the seed's pages while it runs (`page-trash.spec.ts` tests it).
      cells(page, 6).first()
    ).toHaveText(/^\d{4}\. \d{2}\. \d{2}\. \d{2}:\d{2}$/)

    await page.getByRole("button", { name: "Cím", exact: true }).click()
    // „Cu” before „Cs”.
    await expect(titleCells(page)).toHaveText([
      "Cukros próbaoldal",
      "Csengős próbaoldal",
      "Őszi próbaoldal",
      "Őszi próbaoldal?",
    ])
  })

  test("keeps both the search and a sort clicked just before the search starts", async ({
    page,
  }) => {
    const box = await openPages(page, "")
    const sort = page.getByRole("button", { name: "Cím", exact: true })
    const button = await sort.elementHandle()
    await expect(titleCells(page).first()).toBeVisible()
    // In the page, because Playwright's own click cannot be timed this closely:
    // the list searches 500 ms after the edit (`ListFilterForm.tsx`), before
    // React has shown the sort.
    await box.evaluate((input: HTMLInputElement, header) => {
      setTimeout(() => {
        ;(header as HTMLElement).click()
      }, 495)
      input.focus()
      document.execCommand("insertText", false, "próbaoldal")
    }, button)
    await expect(page).toHaveURL(/[?&]filter=[^&]*q/)
    await expect(titleCells(page)).toHaveText([
      "Cukros próbaoldal",
      "Csengős próbaoldal",
      "Őszi próbaoldal",
      "Őszi próbaoldal?",
    ])
    await expect(page).toHaveURL(/[?&]sort=title(&|$)/)
  })

  test("searches the titles, the internal notes and the slugs, and filters by state", async ({
    page,
  }) => {
    const box = await openPages(page, "CUKROS PROBA")
    await expect(titleCells(page)).toHaveText(["Cukros próbaoldal"])
    await box.fill("kitalalt jegyzet")
    await expect(titleCells(page)).toHaveText(["Csengős próbaoldal"])
    await box.fill("oszi-probaoldal")
    await expect(titleCells(page)).toHaveText([
      "Őszi próbaoldal?",
      "Őszi próbaoldal",
    ])
    await page
      .getByRole("button", { name: "Szűrő hozzáadása", exact: true })
      .click()
    await page
      .getByRole("menuitemcheckbox", { name: "Állapot", exact: true })
      .click()
    await page.getByRole("combobox", { name: "Állapot", exact: true }).click()
    await page.getByRole("option", { name: "Rejtett", exact: true }).click()
    await expect(titleCells(page)).toHaveText(["Őszi próbaoldal?"])
  })
})
