/**
 * The „Események” list in a real browser against backend3 (parity EVT-01,
 * EVT-03; ADR 0010): the latest start first, with the id as the tie-break of
 * two events that start together (SHR-03), the start and the end as the
 * Budapest wall times that the seed wrote, in the Hungarian form of ADR 0021
 * §5, a sort by start and by title in the Hungarian alphabet (ADR 0020 §4),
 * and the search by title and description, whatever the case and accents.
 * Every test also passes the CSP and console guard of `fixtures.ts`. The
 * paging is the label list's (`labels.spec.ts`).
 *
 * The browser runs in another time zone than Budapest's, New York's, so a
 * screen that converted the server's wall times with the browser's zone
 * would show them hours off.
 *
 * It needs the seed account and the seed's events (`seed-events.ts`):
 * `LOCO_ENV=e2e cargo loco db seed` after the server has migrated
 * `backend3_e2e` (the E2E CI job does both). Each test searches for a term
 * that only seeded events hold.
 */
import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_EVENTS } from "./seed-events.ts"

test.use({ timezoneId: "America/New_York" })

/**
 * The seeded events in the list's default order: the latest start first,
 * and of two that start together the one seeded later (the higher id). No
 * seeded time is in the repeated autumn hour, so the wall times sort as the
 * instants do.
 */
const LATEST_FIRST = SEED_EVENTS.map((event, index) => ({ event, index }))
  .sort((a, b) => b.event[3].localeCompare(a.event[3]) || b.index - a.index)
  .map(({ event }) => event)

/**
 * A wall time as the list shows it: `2026. 10. 24. 14:05`.
 *
 * @param wall - the wall time as the API sends it, `YYYY-MM-DD HH:MM:SS`.
 * @returns the shown text.
 */
function shown(wall: string): string {
  return wall.replace(
    /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}):\d{2}$/,
    "$1. $2. $3. $4:$5"
  )
}

/**
 * The cells of one of the event's columns of the table's rows, top to
 * bottom.
 *
 * @param page - the test's page.
 * @param column - the column's number among the event's fields, from 1:
 *   the title is the first. The table's own first column, the row's tick
 *   box for the selection (ADR 0056), comes before them.
 * @returns the locator of that cell of every body row.
 */
function cells(page: Page, column: number): Locator {
  return page.locator(`table tbody tr td:nth-child(${String(column + 1)})`)
}

/**
 * Signs in and opens the event list from the sidebar, searched for `term`.
 *
 * @param page - the test's page.
 * @param term - what to type into the search box.
 * @returns the search box.
 */
async function openEvents(page: Page, term: string): Promise<Locator> {
  await signIn(page)
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name: "Események", exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "Események", exact: true })
  ).toBeVisible()
  const box = page.getByRole("textbox", { name: "Keresés", exact: true })
  await box.fill(term)
  return box
}

test.describe("the „Események” list", () => {
  test("lists the latest start first, with the Budapest wall times as the seed wrote them", async ({
    page,
  }) => {
    await openEvents(page, "próba")
    await expect(
      cells(page, 1),
      "the seed's events: run `LOCO_ENV=e2e cargo loco db seed` first"
    ).toHaveText(LATEST_FIRST.map(([title]) => title))
    await expect(cells(page, 2)).toHaveText(
      LATEST_FIRST.map(([, description]) => description ?? "")
    )
    await expect(cells(page, 3)).toHaveText(
      LATEST_FIRST.map(([, , , startsAt]) => shown(startsAt))
    )
    await expect(cells(page, 4)).toHaveText(
      LATEST_FIRST.map(([, , , , endsAt]) => shown(endsAt))
    )
    // The whole-day event, 00:00 to 23:59 of its day (EVT-03), in New York's
    // browser too.
    const wholeDay = page.locator("table tbody tr", {
      hasText: "Cukrászati próbanap",
    })
    // Between the tick box and the buttons.
    await expect(
      wholeDay.locator("td:not(:first-child):not(:last-child)")
    ).toHaveText([
      "Cukrászati próbanap",
      "",
      "2026. 12. 01. 00:00",
      "2026. 12. 01. 23:59",
    ])
  })

  test("sorts by start, two events that start together by id, and by title in the Hungarian alphabet", async ({
    page,
  }) => {
    await openEvents(page, "próba")
    await expect(cells(page, 1)).toHaveText(
      LATEST_FIRST.map(([title]) => title)
    )
    await page.getByRole("button", { name: "Kezdete", exact: true }).click()
    await expect(page).toHaveURL(/[?&]order=ASC(&|$)/)
    // „Őszi próbatúra” and „Csillagászati próbaest” start together: the
    // tie-break keeps the higher id first in both directions (SHR-03).
    await expect(cells(page, 1)).toHaveText([
      "Ábra-próbaverseny",
      "Őszi próbatúra",
      "Csillagászati próbaest",
      "Cukrászati próbanap",
      "Zúgó próbakoncert",
      "Zsákbamacska próbavásár",
    ])
    await page.getByRole("button", { name: "Cím", exact: true }).click()
    // „Cu” before „Cs”, „Zú” before „Zs”.
    await expect(cells(page, 1)).toHaveText([
      "Ábra-próbaverseny",
      "Cukrászati próbanap",
      "Csillagászati próbaest",
      "Őszi próbatúra",
      "Zúgó próbakoncert",
      "Zsákbamacska próbavásár",
    ])
    await expect(page).toHaveURL(/[?&]sort=title(&|$)/)
  })

  test("searches the titles and the descriptions, whatever the case and accents", async ({
    page,
  }) => {
    const box = await openEvents(page, "AULABAN")
    await expect(cells(page, 1)).toHaveText([
      "Zsákbamacska próbavásár",
      "Ábra-próbaverseny",
    ])
    await box.fill("tavcsoves")
    await expect(cells(page, 1)).toHaveText(["Csillagászati próbaest"])
    await box.fill("ZÚGÓ PRÓBA")
    await expect(cells(page, 1)).toHaveText(["Zúgó próbakoncert"])
  })
})
