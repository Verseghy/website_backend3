/**
 * The canteen's dishes, „Ételek”, in a real browser against backend3 (parity
 * DSH-01, DSH-02, DSH-03; ADR 0018 §4.1, ADR 0020): a new dish that starts
 * as a soup, as in backend1, created with another course chosen in the form,
 * whose edit shows in its history with the courses named in Hungarian; an
 * empty name never sent, and a name that is too long refused at its input;
 * and the list in the Hungarian alphabet, with two dishes of one name, found
 * by a search that ignores case and accents.
 *
 * It needs the seed account, an admin, and deletes each test's dishes for good
 * when the test ends (`written-dishes.ts`); the trash itself is
 * `dish-trash.spec.ts`'s. Every name holds random characters, so the tests
 * that run beside each other find only their own dishes.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { purgeDishes } from "./written-dishes.ts"

/** The dishes' endpoint. */
const DISHES_PATH = "/api/admin/dishes"

/** The admin's path of the dish list. */
const LIST = "/admin/dishes"

/** The label of the save button that stays on the edit page. */
const GO_ON = "Mentés és szerkesztés"

/** The label of the save button that goes back to the list. */
const BACK = "Mentés és vissza"

// The refusal that the test provokes: a name that is too long.
test.use({
  expectedHttpErrors: [[{ status: 422, path: DISHES_PATH }], { scope: "test" }],
})

/** The ids of the dishes that the running test has created. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgeDishes(page, ids)
})

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the name input, the course's group and its three radio buttons.
 */
function inputs(page: Page) {
  const radio = (name: string) => page.getByRole("radio", { name, exact: true })
  return {
    name: page.getByRole("textbox", { name: /^Név/ }),
    course: page.getByRole("radiogroup", { name: "Fogás" }),
    soup: radio("Leves"),
    mainDish: radio("Főétel"),
    dessert: radio("Desszert"),
  }
}

/**
 * Presses a save button and waits for the server's answer. With the keyboard,
 * as in `menu-items.spec.ts`: the notice of a refused save lies over the
 * buttons. A created dish joins {@link written}.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(DISHES_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).press("Enter")
  const response = await answer
  const body = (await response.json()) as unknown
  if (response.status() === 201) {
    written.push((body as { id: number }).id)
  }
  return { status: response.status(), body }
}

/**
 * Creates a dish through the API, as the form would.
 *
 * @param page - the signed-in page.
 * @param name - the dish's name.
 * @param course - its course.
 */
async function createDish(page: Page, name: string, course: string) {
  const response = await page.request.post(DISHES_PATH, {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { name, course },
  })
  expect(response.status(), `POST ${name}`).toBe(201)
  written.push(((await response.json()) as { id: number }).id)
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
    page.getByRole("heading", { name: "Étel létrehozása" })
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

test.describe("the „Ételek”", () => {
  test("create a dish with its course, edit it, and show both saves in its history", async ({
    page,
  }) => {
    const unique = randomUUID().slice(0, 8)
    const first = `E2E rántott sajt ${unique}`
    const second = `E2E somlói galuska ${unique}`
    const { name, course, soup, mainDish, dessert } = inputs(page)
    await signIn(page)

    await openCreate(page)
    // A new dish is a soup until the editor picks another course, as
    // backend1's form had it (DSH-02).
    await expect(course).toHaveAttribute("aria-required", "true")
    await expect(soup).toBeChecked()
    await expect(mainDish).not.toBeChecked()
    await expect(dessert).not.toBeChecked()
    await name.fill(` ${first} `)
    await mainDish.click()
    const created = await save(page, GO_ON, "POST")
    expect(created).toMatchObject({
      status: 201,
      body: { name: first, course: "main_dish" },
    })
    const { id } = created.body as { id: number }
    await expect(page).toHaveURL(new RegExp(`${LIST}/${String(id)}$`))
    await expect(
      page.getByRole("heading", { name: `Étel szerkesztése: ${first}` })
    ).toBeVisible()
    await expect(mainDish).toBeChecked()

    await name.fill(second)
    await dessert.click()
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { id, name: second, course: "dessert" },
    })

    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    const revisions = historyRows(page, "Változatok")
    await expect(revisions).toHaveCount(2)
    await expect(revisions.first()).toContainText(SEED_ACCOUNT.name)
    await expect(revisions.first()).toContainText("Módosítás")
    await expect(revisions.last()).toContainText("Létrehozás")
    // The course by its Hungarian name, not its identifier.
    const compared = historyRows(page, "Összehasonlítás")
    await expect(compared.filter({ hasText: "Fogás" })).toContainText(
      "FőételDesszert"
    )
    await expect(compared.filter({ hasText: "Név" })).toContainText(
      `${first}${second}`
    )
    const entries = historyRows(page, "Tevékenységnapló")
    await expect(entries).toHaveCount(2)
    await expect(entries.first()).toContainText("Módosítás")
  })

  test("never send an empty name, and refuse a name that is too long at its input", async ({
    page,
  }) => {
    const unique = randomUUID().slice(0, 8)
    const { name, soup } = inputs(page)
    await signIn(page)
    await openCreate(page)

    // No name: the form refuses before a request.
    const posts: string[] = []
    page.on("request", (request) => {
      if (
        request.method() === "POST" &&
        new URL(request.url()).pathname === DISHES_PATH
      ) {
        posts.push(request.url())
      }
    })
    await page.getByRole("button", { name: BACK, exact: true }).press("Enter")
    await expect(name).toHaveAccessibleDescription(/Kötelező/)
    expect(posts).toEqual([])

    // 65 characters, counted as the server counts them (DSH-02: up to 64),
    // with the course that a new dish starts with.
    await name.fill(`E2E ${unique} ${"ő".repeat(52)}`)
    await expect(soup).toBeChecked()
    expect(await save(page, BACK, "POST")).toMatchObject({
      status: 422,
      body: { error: "field_too_long", field: "name", params: { max: 64 } },
    })
    await expect(name).toHaveAccessibleDescription(
      /Legfeljebb 64 karakter lehet\./
    )
    await expect(page).toHaveURL(new RegExp(`${LIST}/create$`))
  })

  test("list the names in the Hungarian alphabet, the newer of one name first, and find them whatever the case and accents", async ({
    page,
  }) => {
    const unique = `E2E étel ${randomUUID().slice(0, 8)}`
    await signIn(page)
    // Created out of order, so that only the server's sort puts them in
    // order: „cs” after „cu”, „zs” after „zú” (ADR 0020 §4).
    for (const [word, course] of [
      ["zsák", "dessert"],
      ["cukor", "soup"],
      ["csiga", "main_dish"],
      ["ábra", "soup"],
      ["zúgó", "main_dish"],
      // A second dish of a name that another has (DSH-03).
      ["cukor", "dessert"],
    ]) {
      await createDish(page, `${unique} ${word}`, course)
    }

    await page.goto(LIST)
    await expect(page.getByRole("heading", { name: "Ételek" })).toBeVisible()
    const search = page.getByRole("textbox", { name: "Keresés" })
    await search.fill(unique.toUpperCase())
    // The name and the course of each row, between the row's tick box for
    // the selection (ADR 0056) and its buttons.
    const shown = page
      .locator("table tbody tr")
      .filter({ hasText: unique })
      .locator("td:not(:first-child):not(:last-child)")
    await expect(shown).toHaveText([
      `${unique} ábra`,
      "Leves",
      `${unique} cukor`,
      "Desszert",
      `${unique} cukor`,
      "Leves",
      `${unique} csiga`,
      "Főétel",
      `${unique} zúgó`,
      "Főétel",
      `${unique} zsák`,
      "Desszert",
    ])

    // Without the accents and in capitals, the search finds „ábra” alone.
    await search.fill(`${unique.replace("étel", "ETEL")} ABRA`)
    await expect(shown).toHaveText([`${unique} ábra`, "Leves"])
  })
})
