/**
 * The canteen's week view „Heti étlap” in a real browser against backend3
 * (ADR 0018 §4.2; ADR 0010, ADR 0021 §5): the screen opens on the week that
 * the server names, the week after today's in Budapest; the week picker's
 * label and its buttons step through the turn of the year, 2026-W53 to
 * 2027-W01 and back, each week in the address; a week shows its seeded days
 * with their dishes by course, a weekend day apart; a day's link opens its
 * edit form and an empty weekday's the create form with its date filled in;
 * and a week that does not exist, 2027-W53, is refused. Every test also
 * passes the CSP and console guard of `fixtures.ts`.
 *
 * The browser runs in another time zone than Budapest's, New York's, so a
 * screen that turned a calendar day into a `Date` would show it a day early.
 *
 * It needs the seed account and the seed's canteen days
 * (`seed-canteen-days.ts`): `LOCO_ENV=e2e cargo loco db seed` after the
 * server has migrated `backend3_e2e`. It writes nothing: its links open the
 * forms without saving them. The weeks it reads hold only seeded days; the
 * form's test (`canteen-day-form.spec.ts`) writes days decades later.
 */
import type { Page } from "@playwright/test"

// `CanteenWeekDefaultsResponse` imports this binding without the file
// extension that the suite's module resolution needs, so the test spells it
// out over the binding that it holds.
import type { CanteenWeekRef } from "../src/bindings/CanteenWeekRef.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_CANTEEN_DAYS } from "./seed-canteen-days.ts"

test.use({ timezoneId: "America/New_York" })

/** The admin's path of the week view. */
const SCREEN = "/admin/canteen_weeks"

/** The label of 2026-W53, the week of the turn of the year. */
const W53 = "2026. 53. hét (dec. 28. – jan. 1.)"

/** The label of 2027-W01, which follows it. */
const W01 = "2027. 1. hét (jan. 4. – jan. 8.)"

/**
 * The seeded day of a date.
 *
 * @param date - the day, `YYYY-MM-DD`.
 * @returns its seed line.
 */
function seeded(date: string) {
  const day = SEED_CANTEEN_DAYS.find(([seedDate]) => seedDate === date)
  if (day === undefined) {
    throw new Error(`the seed has no day on ${date}`)
  }
  return day
}

/**
 * The row of a day in a table of the week.
 *
 * @param page - the test's page.
 * @param table - the table's accessible name.
 * @param shown - the day as the grid shows it, `2027. 01. 04.`.
 * @returns the row.
 */
function dayRow(page: Page, table: string, shown: string) {
  return page
    .getByRole("table", { name: table, exact: true })
    .getByRole("row")
    .filter({ hasText: shown })
}

test.describe("„Heti étlap”", () => {
  test("opens on the week after today's by the server's clock", async ({
    page,
  }) => {
    await signIn(page)
    const defaults = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/admin/canteen-weeks/defaults"
    )
    await page.goto(SCREEN)
    const answer = await defaults
    expect(answer.status()).toBe(200)
    const { week } = (await answer.json()) as { week: CanteenWeekRef }
    await expect(page).toHaveURL(
      `${SCREEN}/${String(week.iso_year)}/${String(week.iso_week)}`
    )
    await expect(
      page.getByRole("heading", {
        name: new RegExp(
          `^${String(week.iso_year)}\\. ${String(week.iso_week)}\\. hét \\(`
        ),
      })
    ).toBeVisible()
    // The sidebar leads to the screen; the breadcrumb names it too.
    await expect(
      page
        .locator('[data-sidebar="content"]')
        .getByRole("link", { name: "Heti étlap", exact: true })
    ).toHaveAttribute("href", SCREEN)
  })

  test("steps from 2026-W53 to 2027-W01 and back, showing each week's days", async ({
    page,
  }) => {
    await signIn(page)
    await page.goto(`${SCREEN}/2026/53`)
    await expect(page.getByRole("heading", { name: W53 })).toBeVisible()
    await expect(
      page.getByRole("table", { name: W53 }).getByText("Nincs étlap")
    ).toHaveCount(5)

    await page.getByRole("link", { name: "Következő hét" }).click()
    await expect(page).toHaveURL(`${SCREEN}/2027/1`)
    await expect(page.getByRole("heading", { name: W01 })).toBeVisible()
    const [, , dishes] = seeded("2027-01-04")
    const monday = dayRow(page, W01, "2027. 01. 04.")
    await expect(monday.getByRole("rowheader")).toHaveText("Hétfő2027. 01. 04.")
    // Soups first, then the main dishes, then the desserts.
    await expect(monday.locator("li")).toHaveText([
      `Leves: ${dishes[1]?.[0] ?? ""}`,
      `Főétel: ${dishes[0]?.[0] ?? ""}`,
      `Desszert: ${dishes[2]?.[0] ?? ""}`,
    ])
    await expect(
      dayRow(page, W01, "2027. 01. 05.").getByText("Nincs étlap")
    ).toBeVisible()

    await page.getByRole("link", { name: "Előző hét" }).click()
    await expect(page).toHaveURL(`${SCREEN}/2026/53`)
    await expect(page.getByRole("heading", { name: W53 })).toBeVisible()
    await page.goBack()
    await expect(page.getByRole("heading", { name: W01 })).toBeVisible()
  })

  test("shows a Saturday school day apart from the weekdays", async ({
    page,
  }) => {
    await signIn(page)
    await page.goto(`${SCREEN}/2026/43`)
    const label = "2026. 43. hét (okt. 19. – okt. 23.)"
    await expect(page.getByRole("heading", { name: label })).toBeVisible()
    const saturday = dayRow(page, "Hétvégi napok", "2026. 10. 24.")
    await expect(saturday.getByRole("rowheader")).toHaveText(
      "Szombat2026. 10. 24."
    )
    await expect(saturday.locator("li")).toHaveText([
      "Leves: Húsleves",
      "Főétel: Túrós csusza",
    ])
    await expect(
      page.getByRole("table", { name: label }).getByText("2026. 10. 24.")
    ).toHaveCount(0)
  })

  test("leads to a day's edit form and to an empty weekday's create form with its date", async ({
    page,
  }) => {
    await signIn(page)
    await page.goto(`${SCREEN}/2027/1`)
    await page
      .getByRole("link", { name: "2027. 01. 04. étlapjának szerkesztése" })
      .click()
    await expect(page).toHaveURL(/\/admin\/canteen_days\/\d+$/)
    await expect(page.getByRole("textbox", { name: /^Dátum/ })).toHaveValue(
      "2027. 01. 04."
    )

    await page.goBack()
    await page
      .getByRole("link", {
        name: "Étlap felvétele erre a napra: 2027. 01. 05.",
      })
      .click()
    await expect(page).toHaveURL(/\/admin\/canteen_days\/create\?source=/)
    await expect(page.getByRole("textbox", { name: /^Dátum/ })).toHaveValue(
      "2027. 01. 05."
    )
  })

  test.describe("a week that does not exist", () => {
    test.use({
      expectedHttpErrors: [
        { status: 404, path: "/api/admin/canteen-weeks/2027/53" },
      ],
    })

    test("is refused, with a link to the opening week", async ({ page }) => {
      await signIn(page)
      await page.goto(`${SCREEN}/2027/53`)
      const alert = page.getByRole("alert").filter({ hasText: "nem található" })
      await expect(alert).toBeVisible()
      await alert.getByRole("link", { name: "Ugrás a következő hétre" }).click()
      await expect(page).toHaveURL(new RegExp(`${SCREEN}/\\d+/\\d+$`))
    })
  })
})
