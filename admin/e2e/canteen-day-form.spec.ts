/**
 * The single-day canteen form in a real browser against backend3 (parity
 * CAN-02, CAN-03; ADR 0018 §4.5, ADR 0010, ADR 0011 §4): a day created with
 * three dishes in slots whose order is neither the courses' nor the ids',
 * edited to another order, and restored to its first version, each save
 * answered with the dishes in their slots' order, and the list showing the
 * two main dishes in that order after the revert; the dish picker of each
 * slot (ADR 0018 §4.3): a repeated name told apart by its usage count and
 * last day, „Új étel” offered beside a partial match and beside a dish of
 * another course with the name but not beside a dish of the slot's course
 * with the name in another case and without accents (research: DECISIONS
 * R66 (D306)), dishes created inline in the slot's course, one of them after
 * the course was switched, and an inline create refused because another
 * editor created the name meanwhile, which offers that dish; and the
 * server's rules at their inputs: one dish under the slots, and a day that
 * another live day has at the day; and the date's calendar in an English
 * browser, in Hungarian with Monday first, used with the keyboard alone.
 *
 * The browser runs in another time zone than Budapest's, New York's, so a
 * form that turned the calendar day into a `Date` would save the day before.
 *
 * It needs the seed account, an admin. Each test's days are deleted for good
 * when the test ends, and then its dishes, those that the picker created
 * included, which no day names by then (`written-canteen-days.ts`,
 * `written-dishes.ts`). Every dish's name holds random characters and every
 * day is a random day of 2040 to 2089, decades ahead and before the trash
 * test's (`canteen-day-trash.spec.ts`), so the tests that run beside each
 * other find only their own records; the list's test
 * (`canteen-days.spec.ts`) reads only the seed's days.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, expectEditPage, signIn, test } from "./fixtures.ts"
import { expectNewestInHistory } from "./history.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import {
  DAYS_PATH,
  purgeCanteenDays,
  randomDay as randomDayOf,
  type WrittenDay,
} from "./written-canteen-days.ts"
import { purgeDishes } from "./written-dishes.ts"

test.use({ timezoneId: "America/New_York" })

/** The dishes' endpoint. */
const DISHES_PATH = "/api/admin/dishes"

/** The dish picker's endpoint (ADR 0018 §4.3). */
const PICKER_PATH = `${DISHES_PATH}/picker`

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

test.afterEach(async ({ page }) => {
  const { canteen_days, dishes } = written
  written = { canteen_days: [], dishes: [] }
  // The days first: no day then names the dishes.
  await purgeCanteenDays(page, canteen_days)
  await purgeDishes(page, dishes)
})

/**
 * A random calendar day between 2040 and 2089, which no seeded day and,
 * most likely, no other test's day has.
 *
 * @returns the day as the API sends it and as the form shows it.
 */
function randomDay(): WrittenDay {
  return randomDayOf(2040, 2089)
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
 * Escapes a text for a regular expression.
 *
 * @param text - the text, such as a dish's name.
 * @returns the expression's source that matches exactly the text.
 */
const literal = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")

/**
 * Opens a slot's dish picker.
 *
 * @param page - the test's page.
 * @param slot - the slot's index, 0 to 2.
 * @returns the popup and its search box.
 */
async function openPicker(page: Page, slot: 0 | 1 | 2) {
  await page
    .getByRole("button", {
      name: new RegExp(`^${SLOTS[slot]} (Kiválasztás|Csere)$`),
    })
    .click()
  const popup = page.getByRole("dialog", { name: SLOTS[slot], exact: true })
  const search = popup.getByRole("combobox", { name: "Keresés név szerint" })
  await expect(search).toBeVisible()
  return { popup, search }
}

/**
 * Types a term into an open picker and waits for its answer, as in
 * `menu-items.spec.ts`: the picker takes no Enter while its list is busy,
 * and a click on a list that is being replaced may land beside the option.
 *
 * @param picker - the popup and its search box, as {@link openPicker} gives
 *   them.
 * @param picker.popup - the popup.
 * @param picker.search - its search box.
 * @param term - the term.
 */
async function search(
  { popup, search: box }: Awaited<ReturnType<typeof openPicker>>,
  term: string
) {
  await box.fill(term)
  await expect(popup.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
}

/**
 * Fills a slot with a dish through its picker, found by its name.
 *
 * @param page - the test's page.
 * @param slot - the slot's index, 0 to 2.
 * @param name - the dish's name.
 * @param course - whether the slot's course is the dish's (`same`), so that
 *   the picker offers only the dish, or another (`other`), so that it offers
 *   „Új étel” for the name after it (research: DECISIONS R66 (D306)).
 */
async function choose(
  page: Page,
  slot: 0 | 1 | 2,
  name: string,
  course: "same" | "other"
) {
  const picker = await openPicker(page, slot)
  await search(picker, name)
  // The option names the dish and the days that use it.
  await expect(picker.popup.getByRole("option")).toHaveText([
    new RegExp(`^${literal(name)} \\d+ napon`),
    ...(course === "other" ? [`Új étel: ${name}`] : []),
  ])
  // The dish is highlighted first.
  await picker.search.press("Enter")
  // The popup closes by itself; the next slot's popup must not meet it.
  await expect(picker.search).toBeHidden()
  await expect(slotDish(page, slot)).toHaveText(name)
}

/**
 * Creates a dish in an open picker with „Új étel”, here for a term that
 * matches nothing. The new dish joins {@link written}.
 *
 * @param page - the test's page.
 * @param picker - the open picker, as {@link openPicker} gives it.
 * @param name - the new dish's name, which no dish's name contains.
 * @returns the server's answer to the create: its status and body.
 */
async function createInPicker(
  page: Page,
  picker: Awaited<ReturnType<typeof openPicker>>,
  name: string
) {
  await search(picker, name)
  await expect(picker.popup.getByRole("status")).toHaveText("Nincs találat.")
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === PICKER_PATH &&
      response.request().method() === "POST"
  )
  await picker.popup
    .getByRole("option", { name: `Új étel: ${name}`, exact: true })
    .click()
  const response = await answer
  const body = (await response.json()) as { id: number }
  if (response.status() === 201) {
    written.dishes.push(body.id)
  }
  return { status: response.status(), body }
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
 * keyboard, as in `post-forms.spec.ts`. A created day joins {@link written}.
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
    // Each slot gets a dish of another course than its own.
    await choose(page, 0, first, "other")
    await choose(page, 1, soup, "other")
    await choose(page, 2, second, "other")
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

    // The two main dishes change places; each slot took its dish's course.
    await choose(page, 0, second, "same")
    await choose(page, 2, first, "same")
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

  test("picks a repeated dish by its usage, and creates dishes inline in the slot's course", async ({
    page,
  }) => {
    const unique = randomUUID().slice(0, 8)
    const soup = `E2E menzaleves ${unique}`
    const repeated = `E2E menzaismétlés ${unique}`
    const newSoup = `E2E új leves ${unique}`
    const newMain = `E2E új főétel ${unique}`
    const used = randomDay()
    let day = randomDay()
    while (day.iso === used.iso) {
      day = randomDay()
    }
    await signIn(page)
    // Two main dishes of one name, as the legacy data has them (DSH-03):
    // one used on a day, the other on none.
    const soupId = await createDish(page, soup, "soup")
    await createDish(page, repeated, "main_dish")
    const usedId = await createDish(page, repeated, "main_dish")
    await createDay(page, used.iso, [soupId, usedId])

    await openCreate(page)
    await page.getByRole("textbox", { name: /^Dátum/ }).fill(day.shown)
    // The second slot is a main dish's: the used one comes first, and both
    // show their counts and, for the repeated name, the last day.
    const second = await openPicker(page, 1)
    await expect(
      second.popup.getByRole("radio", { name: "Főétel", exact: true })
    ).toBeChecked()
    // „Új étel” stands after dishes that only contain the term, and after a
    // dish of another course with the name (research: DECISIONS R66 (D306)).
    const partial = `ismétlés ${unique}`
    await search(second, partial)
    await expect(second.popup.getByRole("option")).toHaveText([
      `${repeated} 1 napon, utoljára ${used.shown}`,
      `${repeated} 0 napon`,
      `Új étel: ${partial}`,
    ])
    await search(second, soup)
    await expect(second.popup.getByRole("option")).toHaveText([
      `${soup} 1 napon`,
      `Új étel: ${soup}`,
    ])
    // Not when a dish of the slot's course has the name, compared without
    // regard to case and accents: the editor picks one of those.
    await search(second, `e2e MENZAISMETLES ${unique.toUpperCase()}`)
    await expect(
      second.popup.getByRole("group", { name: "Főétel", exact: true })
    ).toBeVisible()
    await expect(second.popup.getByRole("option")).toHaveText([
      `${repeated} 1 napon, utoljára ${used.shown}`,
      `${repeated} 0 napon`,
    ])
    await second.search.press("Enter")
    await expect(slotDish(page, 1)).toHaveText(repeated)

    // The first slot is a soup's: a name that no dish has is created there.
    const first = await openPicker(page, 0)
    const soupCreated = await createInPicker(page, first, newSoup)
    expect(soupCreated).toMatchObject({
      status: 201,
      body: { name: newSoup, course: "soup" },
    })
    await expect(first.search).toBeHidden()
    await expect(slotDish(page, 0)).toHaveText(newSoup)

    // The third slot is a dessert's, switched to a main dish.
    const third = await openPicker(page, 2)
    await third.popup
      .getByRole("radio", { name: "Főétel", exact: true })
      .check()
    const mainCreated = await createInPicker(page, third, newMain)
    expect(mainCreated).toMatchObject({
      status: 201,
      body: { name: newMain, course: "main_dish" },
    })
    await expect(slotDish(page, 2)).toHaveText(newMain)

    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 201,
      body: {
        date: day.iso,
        dish_ids: [soupCreated.body.id, usedId, mainCreated.body.id],
      },
    })
    await expectEditPage(page, new RegExp(`${LIST}/\\d+$`))

    // The new soup is used on one day now, which the picker shows.
    const again = await openPicker(page, 0)
    await search(again, newSoup)
    await expect(again.popup.getByRole("option")).toHaveText([
      `${newSoup} 1 napon`,
    ])
  })

  test.describe("an inline create of a name that a dish of the course got meanwhile", () => {
    test.use({
      expectedHttpErrors: [{ status: 409, path: PICKER_PATH }],
    })

    test("is refused, and the picker offers that dish instead", async ({
      page,
    }) => {
      const unique = randomUUID().slice(0, 8)
      const name = `E2E rántott menza ${unique}`
      await signIn(page)
      await openCreate(page)
      const picker = await openPicker(page, 1)
      await search(picker, name)
      await expect(
        picker.popup.getByRole("option", { name: `Új étel: ${name}` })
      ).toBeVisible()
      // Another editor creates the dish meanwhile, in another case and with
      // accents of its own.
      const othersName = `E2E RÁNTOTT MÉNZA ${unique}`
      const othersId = await createDish(page, othersName, "main_dish")
      expect(await createInPicker(page, picker, name)).toMatchObject({
        status: 409,
        body: {
          error: "dish.name_taken",
          field: "name",
          params: { id: othersId, name: othersName },
        },
      })
      await expect(picker.popup.getByRole("alert")).toHaveText(
        `Ebben a fogásban már van „${othersName}” nevű étel (a kis- és nagybetűk és az ékezetek nem számítanak). Válaszd ki azt, vagy adj meg más nevet!`
      )
      await picker.popup
        .getByRole("option", {
          name: `A meglévő „${othersName}” választása`,
        })
        .click()
      await expect(picker.search).toBeHidden()
      await expect(slotDish(page, 1)).toHaveText(othersName)
    })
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
      await choose(page, 1, soup, "other")
      expect(await save(page, GO_ON, "POST")).toMatchObject({
        status: 422,
        body: { error: "canteen.dish_count", field: "dish_ids" },
      })
      await expect(
        page.getByRole("group", { name: /^Ételek/ })
      ).toHaveAccessibleDescription(/legalább két és legfeljebb három étel/)

      await choose(page, 2, main, "other")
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

/** The months as the admin's calendar names them (ADR 0021 §5). */
const MONTHS = [
  "január",
  "február",
  "március",
  "április",
  "május",
  "június",
  "július",
  "augusztus",
  "szeptember",
  "október",
  "november",
  "december",
] as const

test.describe("the date's calendar in an English browser", () => {
  test.use({ locale: "en-US" })

  test("picks the next day with the keyboard alone, in Hungarian with Monday first, and saves that day", async ({
    page,
  }) => {
    const unique = randomUUID().slice(0, 8)
    const soup = `E2E naptárleves ${unique}`
    const main = `E2E naptárfőétel ${unique}`
    const day = randomDay()
    // Every random day is at most the 28th, so the next one is in its month.
    const [year, month, date] = day.iso.split("-")
    const next = `${year}-${month}-${String(Number(date) + 1).padStart(2, "0")}`
    const shown = `${year}. ${month}. ${next.slice(8)}.`
    await signIn(page)
    const soupId = await createDish(page, soup, "soup")
    const mainId = await createDish(page, main, "main_dish")

    await openCreate(page)
    const field = page.getByRole("textbox", { name: /^Dátum/ })
    await field.fill(day.shown)
    // The calendar button follows the field in the tab order.
    await field.press("Tab")
    const opener = page.getByRole("button", { name: /^Dátum/ })
    await expect(opener).toBeFocused()
    await opener.press("Enter")
    const calendar = page.getByRole("dialog", { name: "Dátum kiválasztása" })
    await expect(calendar.getByRole("grid")).toHaveAccessibleName(
      `${String(Number(year))}. ${MONTHS[Number(month) - 1] ?? ""}`
    )
    await expect(calendar.getByRole("columnheader")).toHaveText([
      "H",
      "K",
      "Sze",
      "Cs",
      "P",
      "Szo",
      "V",
    ])
    // The focus is on the field's day, which is marked.
    const focused = calendar.locator("button:focus")
    await expect(focused).toHaveText(String(Number(date)))
    await expect(calendar.locator('td[aria-selected="true"]')).toHaveText(
      String(Number(date))
    )
    await page.keyboard.press("ArrowRight")
    await expect(focused).toHaveText(String(Number(date) + 1))
    await page.keyboard.press("Enter")
    await expect(calendar).toBeHidden()
    await expect(opener).toBeFocused()
    await expect(field).toHaveValue(shown)

    await choose(page, 0, soup, "same")
    await choose(page, 1, main, "same")
    // The edit page shows the new day from the answer to the save, before its
    // own read of it ends: the test waits for that read, since one that the
    // cleanup overtakes would answer 404, which the guard fails.
    const read = page.waitForResponse(
      (response) =>
        response.request().method() === "GET" &&
        /^\/api\/admin\/canteen-days\/\d+$/.test(
          new URL(response.url()).pathname
        )
    )
    // The browser runs in New York's zone: the picked calendar day is saved
    // as it is, never as the day before.
    const created = await save(page, GO_ON, "POST")
    expect(created).toMatchObject({
      status: 201,
      body: { date: next, dish_ids: [soupId, mainId] },
    })
    const { id } = created.body as { id: number }
    await expect(page).toHaveURL(new RegExp(`${LIST}/${String(id)}$`))
    await expect(
      page.getByRole("heading", { name: `Menzanap szerkesztése: ${shown}` })
    ).toBeVisible()
    expect((await read).status()).toBe(200)
    await expect(field).toHaveValue(shown)
  })
})
