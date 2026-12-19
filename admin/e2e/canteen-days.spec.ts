/**
 * The „Menzanapok” list in a real browser against backend3 (parity CAN-01;
 * ADR 0010, ADR 0018 §4.6): the latest date first, each day with its date in
 * the Hungarian form of ADR 0021 §5, its day of the week and its dishes
 * labelled by course, soups first and two of one course in the order of the
 * day's slots; a sort by date; and no sort on the weekday or the dishes, and
 * no search box. Every test also passes the CSP and console guard of
 * `fixtures.ts`. The paging is the label list's (`labels.spec.ts`).
 *
 * The browser runs in another time zone than Budapest's, New York's, so a
 * screen that turned a calendar day into a `Date` would show it a day early.
 *
 * It needs the seed account and the seed's canteen days
 * (`seed-canteen-days.ts`): `LOCO_ENV=e2e cargo loco db seed` after the
 * server has migrated `backend3_e2e` (the E2E CI job does both). The form's
 * and the trash's tests (`canteen-day-form.spec.ts`,
 * `canteen-day-trash.spec.ts`) write days decades after the seed's beside
 * these tests, so they read only the rows of the seed's days, which keep
 * their order among the others.
 */
import type { Locator, Page } from "@playwright/test"

import type { DishCourse } from "../src/bindings/DishCourse.ts"
import type { Weekday } from "../src/bindings/Weekday.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_CANTEEN_DAYS } from "./seed-canteen-days.ts"

test.use({ timezoneId: "America/New_York" })

/** The courses in the order of a meal, as the list orders a day's dishes. */
const COURSES: readonly DishCourse[] = ["soup", "main_dish", "dessert"]

/** Each course as the list labels it (`enums.dish_course`). */
const COURSE_NAMES: Readonly<Record<DishCourse, string>> = {
  soup: "Leves",
  main_dish: "Főétel",
  dessert: "Desszert",
}

/** Each day of the week as the list shows it (`enums.weekday`). */
const WEEKDAY_NAMES: Readonly<Record<Weekday, string>> = {
  monday: "Hétfő",
  tuesday: "Kedd",
  wednesday: "Szerda",
  thursday: "Csütörtök",
  friday: "Péntek",
  saturday: "Szombat",
  sunday: "Vasárnap",
}

/** The seeded days, the latest date first: the list's default order. */
const LATEST_FIRST = [...SEED_CANTEEN_DAYS].sort(([a], [b]) =>
  b.localeCompare(a)
)

/**
 * A day as the list shows it: `2026. 10. 24.`.
 *
 * @param date - the calendar day as the API sends it, `YYYY-MM-DD`.
 * @returns the shown text.
 */
function shownDate(date: string): string {
  return date.replace(/^(\d{4})-(\d{2})-(\d{2})$/, "$1. $2. $3.")
}

/**
 * A day's dishes as the list shows them: by course, two of one course in
 * their slot order (a stable sort keeps it), each labelled by its course.
 *
 * @param dishes - the day's dishes in slot order, as the seed holds them.
 * @returns the texts of the cell's items.
 */
function shownDishes(
  dishes: readonly (readonly [name: string, course: DishCourse])[]
): string[] {
  return [...dishes]
    .sort(([, a], [, b]) => COURSES.indexOf(a) - COURSES.indexOf(b))
    .map(([name, course]) => `${COURSE_NAMES[course]}: ${name}`)
}

/**
 * The date cell of a seeded day's row, as the list shows it. The first cell
 * of a live row is its tick box (`TrashDataTable`), so the date is the
 * second, the weekday the third and the dishes the fourth.
 */
const SEEDED_DATE = new RegExp(
  `^(${SEED_CANTEEN_DAYS.map(([date]) => shownDate(date).replaceAll(".", "\\.")).join("|")})$`
)

/**
 * The table's rows of the seed's days, top to bottom.
 *
 * @param page - the test's page.
 * @returns their locator.
 */
function seededRows(page: Page): Locator {
  return page
    .locator("table tbody tr")
    .filter({ has: page.locator("td:nth-child(2)", { hasText: SEEDED_DATE }) })
}

/**
 * The cells of one column of the seed's days' rows, top to bottom.
 *
 * @param page - the test's page.
 * @param column - the column's number, from 1.
 * @returns the locator of that cell of every such row.
 */
function cells(page: Page, column: number): Locator {
  return seededRows(page).locator(`td:nth-child(${String(column)})`)
}

/**
 * Signs in and opens the canteen day list from the sidebar.
 *
 * @param page - the test's page.
 */
async function openCanteenDays(page: Page): Promise<void> {
  await signIn(page)
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name: "Menzanapok", exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "Menzanapok", exact: true })
  ).toBeVisible()
}

test.describe("the „Menzanapok” list", () => {
  test("lists the latest date first, with the weekday and the dishes by course", async ({
    page,
  }) => {
    await openCanteenDays(page)
    await expect(page).toHaveURL(/\/admin\/canteen_days(\?|$)/)
    await expect(
      cells(page, 2),
      "the seed's canteen days: run `LOCO_ENV=e2e cargo loco db seed` first"
    ).toHaveText(LATEST_FIRST.map(([date]) => shownDate(date)))
    await expect(cells(page, 3)).toHaveText(
      LATEST_FIRST.map(([, weekday]) => WEEKDAY_NAMES[weekday])
    )
    const rows = seededRows(page)
    for (const [index, [, , dishes]] of LATEST_FIRST.entries()) {
      await expect(rows.nth(index).locator("td:nth-child(4) li")).toHaveText(
        shownDishes(dishes)
      )
    }
    // The winter Monday whose two main dishes have the soup between them in
    // its slots, in New York's browser too. Lencsefőzelék, which the day
    // before it in the seed created, has the lower id, so this order is the
    // slots' and not the ids'.
    const monday = page.locator("table tbody tr", { hasText: "2026. 12. 14." })
    await expect(monday.locator("td").nth(2)).toHaveText("Hétfő")
    await expect(monday.locator("li")).toHaveText([
      "Leves: Zöldborsóleves",
      "Főétel: Rakott krumpli",
      "Főétel: Lencsefőzelék",
    ])
  })

  test("sorts by date, and by nothing else", async ({ page }) => {
    await openCanteenDays(page)
    await expect(cells(page, 2)).toHaveText(
      LATEST_FIRST.map(([date]) => shownDate(date))
    )
    await page.getByRole("button", { name: "Dátum", exact: true }).click()
    await expect(page).toHaveURL(/[?&]order=ASC(&|$)/)
    await expect(cells(page, 2)).toHaveText(
      [...LATEST_FIRST].reverse().map(([date]) => shownDate(date))
    )
    // The weekday and the dishes are no stored column of a day, and a day
    // has no text to search.
    const header = page.locator("table thead")
    await expect(header.getByRole("button", { name: "Nap" })).toHaveCount(0)
    await expect(header.getByRole("button", { name: "Ételek" })).toHaveCount(0)
    await expect(page.getByRole("textbox", { name: "Keresés" })).toHaveCount(0)
  })
})
