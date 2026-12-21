/**
 * The canteen's week view „Heti étlap” in a real browser against backend3
 * (ADR 0018 §4.2; ADR 0010, ADR 0021 §5): the screen opens on the week that
 * the server names, the week after today's in Budapest; the week picker's
 * label and its buttons step through the turn of the year, 2026-W53 to
 * 2027-W01 and back, each week in the address; a week shows its seeded days
 * with their dishes in the slots of the week editor, a weekend day apart and
 * read-only; a day's link opens its edit form; a week that does not exist,
 * 2027-W53, is refused; and the week editor saves a week (ADR 0018 §4.4):
 * a day with two main dishes and a day of two dishes entered in one save,
 * and a day whose emptied row the save moves to the trash after the
 * question in the page. Every test also passes the CSP and console guard
 * of `fixtures.ts`.
 *
 * The browser runs in another time zone than Budapest's, New York's, so a
 * screen that turned a calendar day into a `Date` would show it a day early.
 *
 * It needs the seed account and the seed's canteen days
 * (`seed-canteen-days.ts`): `LOCO_ENV=e2e cargo loco db seed` after the
 * server has migrated `backend3_e2e`. Only the save's test writes: its own
 * dishes, with random names, and its days in a random week of 2030 to 2039,
 * which no other test writes (the form's test writes days of 2040 to 2089,
 * the trash's of 2090 to 2098), all deleted for good when it ends
 * (`written-canteen-days.ts`, `written-dishes.ts`). The other weeks it reads
 * hold only seeded days.
 */
import { randomInt } from "node:crypto"

import type { Locator, Page } from "@playwright/test"

// `CanteenWeekDefaultsResponse` imports this binding without the file
// extension that the suite's module resolution needs, so the test spells it
// out over the binding that it holds.
import type { CanteenWeekRef } from "../src/bindings/CanteenWeekRef.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_CANTEEN_DAYS } from "./seed-canteen-days.ts"
import { purgeCanteenDays } from "./written-canteen-days.ts"
import { purgeDishes, writtenDishName } from "./written-dishes.ts"

test.use({ timezoneId: "America/New_York" })

/** The admin's path of the week view. */
const SCREEN = "/admin/canteen_weeks"

/** The label of 2026-W53, the week of the turn of the year. */
const W53 = "2026. 53. hét (dec. 28. – jan. 1.)"

/** The label of 2027-W01, which follows it. */
const W01 = "2027. 1. hét (jan. 4. – jan. 8.)"

/** The button of an empty slot of the week editor, which picks a dish. */
const EMPTY_SLOT = /^\d\. étel Kiválasztás$/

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
    // The seed account may save the week, so each weekday has its three
    // dish pickers (ADR 0018 §4.2), all empty in this week.
    await expect(
      page
        .getByRole("table", { name: W53 })
        .getByRole("button", { name: EMPTY_SLOT })
    ).toHaveCount(15)

    await page.getByRole("link", { name: "Következő hét" }).click()
    await expect(page).toHaveURL(`${SCREEN}/2027/1`)
    await expect(page.getByRole("heading", { name: W01 })).toBeVisible()
    const [, , dishes] = seeded("2027-01-04")
    const monday = dayRow(page, W01, "2027. 01. 04.")
    await expect(monday.getByRole("rowheader")).toHaveText("Hétfő2027. 01. 04.")
    // The slots hold the dishes in the day's slot order, not by course.
    await expect(monday.locator("li")).toHaveText(dishes.map(([name]) => name))
    await expect(
      dayRow(page, W01, "2027. 01. 05.").getByRole("button", {
        name: EMPTY_SLOT,
      })
    ).toHaveCount(3)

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

  test("leads to a day's edit form, while an empty weekday is entered in its row", async ({
    page,
  }) => {
    await signIn(page)
    await page.goto(`${SCREEN}/2027/1`)
    // The week editor has no create link: its row's slots enter the day.
    await expect(
      dayRow(page, W01, "2027. 01. 05.").getByRole("button", {
        name: EMPTY_SLOT,
      })
    ).toHaveCount(3)
    await expect(
      page.getByRole("link", { name: /^Étlap felvétele/ })
    ).toHaveCount(0)
    await page
      .getByRole("link", { name: "2027. 01. 04. étlapjának szerkesztése" })
      .click()
    await expect(page).toHaveURL(/\/admin\/canteen_days\/\d+$/)
    await expect(page.getByRole("textbox", { name: /^Dátum/ })).toHaveValue(
      "2027. 01. 04."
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

/** The labels of a row's three slots, in their order. */
const SLOTS = ["1. étel", "2. étel", "3. étel"] as const

/** The records that the save's test has created, by table. */
let written: { canteen_days: number[]; dishes: number[] } = {
  canteen_days: [],
  dishes: [],
}

test.afterEach(async ({ page }) => {
  const { canteen_days, dishes } = written
  written = { canteen_days: [], dishes: [] }
  // The days first: no day then names the dishes.
  await purgeCanteenDays(page, canteen_days)
  await purgeDishes(page, dishes)
})

/**
 * Creates a dish through the API; it joins {@link written}.
 *
 * @param page - the signed-in page.
 * @param course - its course.
 * @returns its id and its random name.
 */
async function createDish(
  page: Page,
  course: "soup" | "main_dish" | "dessert"
): Promise<{ id: number; name: string }> {
  const name = writtenDishName()
  const response = await page.request.post("/api/admin/dishes", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { name, course },
  })
  expect(response.status(), `POST ${name}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.dishes.push(id)
  return { id, name }
}

/**
 * The group of a weekday's slots in the week editor, which its row's
 * heading names.
 *
 * @param page - the test's page.
 * @param shown - the weekday's date as the row shows it, `2031. 03. 04.`.
 * @returns the group.
 */
function rowSlots(page: Page, shown: string): Locator {
  return page.getByRole("group", {
    name: new RegExp(shown.replaceAll(".", "\\.")),
  })
}

/**
 * The dish that a slot of a row shows.
 *
 * @param row - the row's group.
 * @param slot - the slot's index, 0 to 2.
 * @returns the locator of its chosen dish.
 */
function slotDish(row: Locator, slot: 0 | 1 | 2): Locator {
  return row
    .getByRole("list", { name: SLOTS[slot], exact: true })
    .getByRole("listitem")
}

/**
 * Fills a slot of a row with a dish through its picker, found by its
 * random name. With the keyboard, as `canteen-day-form.spec.ts` does: the
 * highlighted dish is the first one once the list has answered.
 *
 * @param page - the test's page.
 * @param row - the row's group.
 * @param slot - the slot's index, 0 to 2.
 * @param name - the dish's name.
 */
async function choose(page: Page, row: Locator, slot: 0 | 1 | 2, name: string) {
  await row
    .getByRole("button", {
      name: new RegExp(`^${SLOTS[slot]} (Kiválasztás|Csere)$`),
    })
    .click()
  const popup = page.getByRole("dialog", { name: SLOTS[slot], exact: true })
  const search = popup.getByRole("combobox", { name: "Keresés név szerint" })
  await search.fill(name)
  await expect(popup.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
  // The option names the dish and the days that use it; a dish of another
  // course than the slot's comes with „Új étel” for the name after it.
  await expect(popup.getByRole("option").first()).toHaveText(
    new RegExp(`^${name} \\d+ napon`)
  )
  await search.press("Enter")
  await expect(search).toBeHidden()
  await expect(slotDish(row, slot)).toHaveText(name)
}

/**
 * Presses „Mentés” of the week editor, or the question's „Mentés és
 * törlés”, and waits for the server's answer to the week save; the days
 * that it created join {@link written}.
 *
 * @param page - the test's page.
 * @param button - what sends the save.
 * @param path - the week's API path.
 * @returns the saved week.
 */
async function saveWeek(page: Page, button: Locator, path: string) {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === path &&
      response.request().method() === "PUT"
  )
  await button.click()
  const response = await answer
  expect(response.status()).toBe(200)
  const week = (await response.json()) as {
    weekdays: { day: { id: number; dish_ids: number[] } | null }[]
  }
  for (const { day } of week.weekdays) {
    if (day !== null && !written.canteen_days.includes(day.id)) {
      written.canteen_days.push(day.id)
    }
  }
  return week
}

test.describe("the week editor", () => {
  test("enters a week with two main dishes on one day, and moves an emptied day to the trash after the question", async ({
    page,
  }) => {
    await signIn(page)
    const soup = await createDish(page, "soup")
    const first = await createDish(page, "main_dish")
    const second = await createDish(page, "main_dish")
    // A week of its own: no other test writes a day of 2030 to 2039.
    const year = randomInt(2030, 2040)
    const number = randomInt(2, 51)
    const path = `/api/admin/canteen-weeks/${String(year)}/${String(number)}`
    const read = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === path &&
        response.request().method() === "GET"
    )
    await page.goto(`${SCREEN}/${String(year)}/${String(number)}`)
    const loaded = (await (await read).json()) as {
      weekdays: { date: string; day: unknown }[]
    }
    expect(loaded.weekdays.map(({ day }) => day)).toEqual([
      null,
      null,
      null,
      null,
      null,
    ])
    const shown = loaded.weekdays.map(
      ({ date }) => date.replaceAll("-", ". ") + "."
    )
    const tuesday = rowSlots(page, shown[1] ?? "")
    const wednesday = rowSlots(page, shown[2] ?? "")

    // Tuesday: the soup, and a main dish in the second slot and another in
    // the third, whose course the picker offers after the slot's own.
    await choose(page, tuesday, 0, soup.name)
    await choose(page, tuesday, 1, first.name)
    await choose(page, tuesday, 2, second.name)
    // Wednesday: two dishes.
    await choose(page, wednesday, 0, soup.name)
    await choose(page, wednesday, 1, second.name)
    const saveButton = page.getByRole("button", { name: "Mentés", exact: true })
    const saved = await saveWeek(page, saveButton, path)
    await expect(page.getByText("A heti étlap mentve.")).toBeVisible()
    expect(saved.weekdays.map(({ day }) => day?.dish_ids ?? null)).toEqual([
      null,
      [soup.id, first.id, second.id],
      [soup.id, second.id],
      null,
      null,
    ])
    // The saved days are the grid's now, each with its link to its form.
    await expect(
      page.getByRole("link", {
        name: `${shown[1] ?? ""} étlapjának szerkesztése`,
      })
    ).toBeVisible()
    await expect(slotDish(tuesday, 2)).toHaveText(second.name)

    // Emptying Wednesday's row asks first, in the page.
    await wednesday
      .getByRole("button", { name: `„${soup.name}” levétele` })
      .click()
    await wednesday
      .getByRole("button", { name: `„${second.name}” levétele` })
      .click()
    await saveButton.click()
    const question = page.getByRole("dialog", {
      name: "Kiürített napok törlése",
    })
    await expect(question.getByRole("listitem")).toHaveText([
      `Szerda, ${shown[2] ?? ""}`,
    ])
    const trashed = await saveWeek(
      page,
      question.getByRole("button", { name: "Mentés és törlés" }),
      path
    )
    expect(trashed.weekdays[2]?.day).toBeNull()
    await expect(
      page.getByRole("link", {
        name: `${shown[2] ?? ""} étlapjának szerkesztése`,
      })
    ).toHaveCount(0)
    // Tuesday stays as saved, with its two main dishes in their slots.
    const tuesdayId = saved.weekdays[1]?.day?.id ?? 0
    const day = await page.request.get(
      `/api/admin/canteen-days/${String(tuesdayId)}`
    )
    expect(day.status()).toBe(200)
    const body = (await day.json()) as {
      dish_ids: number[]
      dishes: { course: string }[]
    }
    expect(body.dish_ids).toEqual([soup.id, first.id, second.id])
    expect(body.dishes.map(({ course }) => course)).toEqual([
      "soup",
      "main_dish",
      "main_dish",
    ])
  })
})
