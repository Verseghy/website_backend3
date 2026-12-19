/**
 * The single-day canteen form in a real browser against backend3 (parity
 * CAN-02, CAN-03; ADR 0018 §4.5, ADR 0010, ADR 0011 §4): a day created with
 * three dishes in slots whose order is neither the courses' nor the ids',
 * edited to another order, and restored to its first version, each save
 * answered with the dishes in their slots' order, and the list showing the
 * two main dishes in that order after the revert; and the server's rules at
 * their inputs: one dish under the slots, and a day that another live day
 * has at the day.
 *
 * The browser runs in another time zone than Budapest's, New York's, so a
 * form that turned the calendar day into a `Date` would save the day before.
 *
 * It needs the seed account. The canteen days have no trash yet, so each
 * test's days are moved out of the live ones with `psql` when the test ends
 * (`database.ts`), and then its dishes the same way: the days still name
 * them, so the dish trash's permanent delete would refuse them (DSH-04).
 * Every dish's name holds random characters and every day is a random day
 * decades ahead, so the tests that run beside each other find only their own
 * records; the list's test (`canteen-days.spec.ts`) reads only the seed's
 * days.
 */
import { randomInt, randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { expectNewestInHistory } from "./history.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

test.use({ timezoneId: "America/New_York" })

/** The canteen days' endpoint. */
const DAYS_PATH = "/api/admin/canteen-days"

/** The dishes' endpoint. */
const DISHES_PATH = "/api/admin/dishes"

/** The admin's path of the canteen day list. */
const LIST = "/admin/canteen_days"

/** The label of the save button that stays on the edit page. */
const GO_ON = "Mentés és szerkesztés"

/** The labels of the three slots, in their order. */
const SLOTS = ["1. étel", "2. étel", "3. étel"] as const

/** The records that the running test has created, by table. */
let written: { canteen_days: number[]; dishes: number[] } = {
  canteen_days: [],
  dishes: [],
}

test.afterEach(async () => {
  const { canteen_days, dishes } = written
  written = { canteen_days: [], dishes: [] }
  // The days first: no live day then names the dishes.
  for (const [table, ids] of [
    ["canteen_days", canteen_days],
    ["dishes", dishes],
  ] as const) {
    for (const id of ids) {
      await updateOneRow(
        `UPDATE ${table} SET deleted_at = CURRENT_TIMESTAMP WHERE id = ${String(id)} AND deleted_at IS NULL`
      )
    }
  }
})

/**
 * A random calendar day between 2040 and 2089, which no seeded day and,
 * most likely, no other test's day has.
 *
 * @returns the day as the API sends it and as the form shows it.
 */
function randomDay(): { iso: string; shown: string } {
  const pad = (value: number) => String(value).padStart(2, "0")
  const year = String(randomInt(2040, 2090))
  const month = pad(randomInt(1, 13))
  const day = pad(randomInt(1, 29))
  return { iso: `${year}-${month}-${day}`, shown: `${year}. ${month}. ${day}.` }
}

/**
 * Creates a dish through the API.
 *
 * @param page - the signed-in page.
 * @param name - the dish's name.
 * @param course - its course.
 * @returns its id.
 */
async function createDish(
  page: Page,
  name: string,
  course: string
): Promise<number> {
  const response = await page.request.post(DISHES_PATH, {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { name, course },
  })
  expect(response.status(), `POST ${name}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.dishes.push(id)
  return id
}

/**
 * Creates a canteen day through the API.
 *
 * @param page - the signed-in page.
 * @param date - the day, `YYYY-MM-DD`.
 * @param dishIds - its dishes, in their slots.
 */
async function createDay(page: Page, date: string, dishIds: number[]) {
  const response = await page.request.post(DAYS_PATH, {
    headers: { Origin: new URL(page.url()).origin },
    data: { date, dish_ids: dishIds },
  })
  expect(response.status(), `POST ${date}`).toBe(201)
  written.canteen_days.push(((await response.json()) as { id: number }).id)
}

/**
 * Fills a slot with a dish through its picker, found by its name.
 *
 * @param page - the test's page.
 * @param slot - the slot's index, 0 to 2.
 * @param name - the dish's name.
 */
async function choose(page: Page, slot: 0 | 1 | 2, name: string) {
  await page
    .getByRole("button", {
      name: new RegExp(`^${SLOTS[slot]} (Kiválasztás|Csere)$`),
    })
    .click()
  const popup = page.getByRole("dialog", { name: SLOTS[slot], exact: true })
  const search = popup.getByRole("combobox", { name: "Keresés név szerint" })
  await search.fill(name)
  // The search's answer first, as in `menu-items.spec.ts`: the picker takes
  // no Enter while its list is busy, and a click on a list that is being
  // replaced may land beside the option.
  await expect(popup.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
  await expect(popup.getByRole("option")).toHaveText([name])
  await search.press("Enter")
  // The popup closes by itself; the next slot's popup must not meet it.
  await expect(search).toBeHidden()
  await expect(slotDish(page, slot)).toHaveText(name)
}

/**
 * The dish that a slot shows.
 *
 * @param page - the test's page.
 * @param slot - the slot's index, 0 to 2.
 * @returns the locator of its chosen dish.
 */
function slotDish(page: Page, slot: 0 | 1 | 2) {
  return page
    .getByRole("list", { name: SLOTS[slot], exact: true })
    .getByRole("listitem")
}

/**
 * Presses a save button and waits for the server's answer. With the
 * keyboard, as in `menu-items.spec.ts`: the notice of a refused save lies
 * over the buttons. A created day joins {@link written}.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(DAYS_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).press("Enter")
  const response = await answer
  const body = (await response.json()) as unknown
  if (response.status() === 201) {
    written.canteen_days.push((body as { id: number }).id)
  }
  return { status: response.status(), body }
}

/**
 * Opens the create form from the list.
 *
 * @param page - the test's page, signed in.
 */
async function openCreate(page: Page) {
  await page.goto(LIST)
  await page.getByRole("link", { name: "Új", exact: true }).click()
  await expect(
    page.getByRole("heading", { name: "Menzanap létrehozása" })
  ).toBeVisible()
}

/**
 * The rows of a table of the history panel, without its header.
 *
 * @param page - the test's page.
 * @param name - the table's name.
 * @returns the rows.
 */
const historyRows = (page: Page, name: string) =>
  page.getByRole("table", { name, exact: true }).locator("tbody tr")

test.describe("the single-day canteen form", () => {
  test("keeps the dishes in their slots' order through a create, an edit and a revert", async ({
    page,
  }) => {
    const unique = randomUUID().slice(0, 8)
    const soup = `E2E menzaleves ${unique}`
    const first = `E2E menzafőétel A ${unique}`
    const second = `E2E menzafőétel B ${unique}`
    const day = randomDay()
    await signIn(page)
    // The second main dish is created first, so that its lower id cannot
    // pass for the slot order.
    const secondId = await createDish(page, second, "main_dish")
    const soupId = await createDish(page, soup, "soup")
    const firstId = await createDish(page, first, "main_dish")

    await openCreate(page)
    await page.getByRole("textbox", { name: /^Dátum/ }).fill(day.shown)
    await choose(page, 0, first)
    await choose(page, 1, soup)
    await choose(page, 2, second)
    const created = await save(page, GO_ON, "POST")
    expect(created).toMatchObject({
      status: 201,
      body: { date: day.iso, dish_ids: [firstId, soupId, secondId] },
    })
    const { id } = created.body as { id: number }
    await expect(page).toHaveURL(new RegExp(`${LIST}/${String(id)}$`))
    await expect(
      page.getByRole("heading", { name: `Menzanap szerkesztése: ${day.shown}` })
    ).toBeVisible()
    await expect(page.getByRole("textbox", { name: /^Dátum/ })).toHaveValue(
      day.shown
    )

    // The two main dishes change places.
    await choose(page, 0, second)
    await choose(page, 2, first)
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { id, dish_ids: [secondId, soupId, firstId] },
    })

    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    const revisions = historyRows(page, "Változatok")
    await expect(revisions).toHaveCount(2)
    await expect(revisions.first()).toContainText(SEED_ACCOUNT.name)
    await expect(revisions.first()).toContainText("Módosítás")
    await expect(revisions.last()).toContainText("Létrehozás")
    const compared = historyRows(page, "Összehasonlítás")
    await expect(compared.filter({ hasText: "Ételek" })).toContainText(
      `${[firstId, soupId, secondId].join(", ")}${[secondId, soupId, firstId].join(", ")}`
    )

    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 1. változat",
      })
      .click()
    await expect(slotDish(page, 0)).toHaveText(first)
    await expect(slotDish(page, 2)).toHaveText(second)
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { id, dish_ids: [firstId, soupId, secondId] },
    })
    await expectNewestInHistory(page, 3)
    await expect(revisions.first()).toContainText(
      "Visszaállítás egy korábbi változatra"
    )

    // The list shows the soup first, then the two main dishes in the
    // restored slots' order.
    await page.goto(`${LIST}?sort=date&order=DESC`)
    await expect(
      page.locator("table tbody tr", { hasText: day.shown }).locator("li")
    ).toHaveText([`Leves: ${soup}`, `Főétel: ${first}`, `Főétel: ${second}`])
  })

  test.describe("refusals", () => {
    // The refusals that the test provokes: one dish, and a taken day.
    test.use({
      expectedHttpErrors: [
        [
          { status: 422, path: DAYS_PATH },
          { status: 409, path: DAYS_PATH },
        ],
        { scope: "test" },
      ],
    })

    test("show one dish under the slots, and a day that another day has at the day", async ({
      page,
    }) => {
      const unique = randomUUID().slice(0, 8)
      const soup = `E2E menzaleves ${unique}`
      const main = `E2E menzafőétel ${unique}`
      const taken = randomDay()
      await signIn(page)
      const soupId = await createDish(page, soup, "soup")
      const mainId = await createDish(page, main, "main_dish")
      await createDay(page, taken.iso, [soupId, mainId])

      await openCreate(page)
      const date = page.getByRole("textbox", { name: /^Dátum/ })
      let other = randomDay()
      while (other.iso === taken.iso) {
        other = randomDay()
      }
      await date.fill(other.shown)
      await choose(page, 1, soup)
      expect(await save(page, GO_ON, "POST")).toMatchObject({
        status: 422,
        body: { error: "canteen.dish_count", field: "dish_ids" },
      })
      await expect(
        page.getByRole("group", { name: /^Ételek/ })
      ).toHaveAccessibleDescription(/legalább két és legfeljebb három étel/)

      await choose(page, 2, main)
      await date.fill(taken.shown)
      expect(await save(page, GO_ON, "POST")).toMatchObject({
        status: 409,
        body: { error: "canteen.date_taken", field: "date" },
      })
      await expect(date).toHaveAccessibleDescription(
        /Erre a napra már van étlap\./
      )
      await expect(page).toHaveURL(new RegExp(`${LIST}/create$`))
    })
  })
})
