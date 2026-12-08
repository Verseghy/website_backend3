/**
 * The label forms in a real browser against backend3 (parity LBL-02; SHR-05,
 * SHR-06, SHR-18): a label created with the colour picker, edited and
 * deleted, its long name cut in the list and whole in the form, and the
 * server's refusals at their inputs in Hungarian.
 *
 * It needs the seed (`seed-labels.ts`), and writes a label of its own
 * (`written-labels.ts`).
 */
import { randomUUID } from "node:crypto"

import type { Locator, Page } from "@playwright/test"

import { truncateText } from "../src/resources/truncate-text.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { deleteOpenLabel, writtenLabelName } from "./written-labels.ts"

/** The labels' endpoint. */
const LABELS_PATH = "/api/admin/labels"

// The refusals that the second test provokes; the first one gets none.
test.use({
  expectedHttpErrors: [
    [
      { status: 409, path: LABELS_PATH },
      { status: 422, path: LABELS_PATH },
    ],
    { scope: "test" },
  ],
})

/**
 * The form's two text inputs. The colour's is found by its field name:
 * Playwright also counts the picker beside it, whose label starts with the
 * same word, as a textbox.
 *
 * @param page - the test's page.
 * @returns the name's and the colour's input.
 */
function inputs(page: Page) {
  return {
    name: page.getByRole("textbox", { name: /^Név/ }),
    color: page.locator('input[name="color"]'),
  }
}

/**
 * Clicks a save button and waits for the server's answer.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status.
 */
async function save(
  page: Page,
  button: string,
  method: "POST" | "PUT"
): Promise<number> {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(LABELS_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).click()
  return (await answer).status()
}

/**
 * Checks that the form led back to the list, and shows every label on one
 * page: the written ones sort last, behind the first 25.
 *
 * @param page - the test's page.
 * @param shown - the cell text of a label's name.
 * @returns the label's row.
 */
async function rowInList(page: Page, shown: string): Promise<Locator> {
  await expect(page).toHaveURL(/\/admin\/labels(\?.*)?$/)
  await page.goto("/admin/labels?perPage=100")
  const cell = page.getByRole("cell", { name: shown, exact: true })
  return page.locator("tbody tr").filter({ has: cell })
}

test.describe("the label forms", () => {
  test("create a label, show its long name cut in the list, edit and delete it", async ({
    page,
  }) => {
    const unique = randomUUID().slice(0, 8)
    const longName = writtenLabelName(
      `${unique} hosszú nevű próbacímke a listacellánál`
    )
    const shortName = writtenLabelName(`${unique} rövid`)
    expect(truncateText(longName)).not.toBe(longName)
    const { name, color } = inputs(page)

    await signIn(page)
    await page.goto("/admin/labels")
    await page.getByRole("link", { name: "Új", exact: true }).click()
    await expect(
      page.getByRole("heading", { name: "Címke létrehozása" })
    ).toBeVisible()
    await name.fill(longName)
    await page.getByLabel("Szín kiválasztása").fill("#8e24aa")
    await expect(color).toHaveValue("#8e24aa")
    expect(await save(page, "Mentés és szerkesztés", "POST")).toBe(201)

    // The new label's edit page, with the full name.
    await expect(page).toHaveURL(/\/admin\/labels\/\d+$/)
    await expect(
      page.getByRole("heading", { name: `Címke szerkesztése: ${longName}` })
    ).toBeVisible()
    await expect(name).toHaveValue(longName)
    await page.getByRole("button", { name: "Mégse" }).click()

    // The list cuts the name; a click on the row opens the form again.
    await (await rowInList(page, truncateText(longName))).click()
    await expect(name).toHaveValue(longName)
    await name.fill(shortName)
    await color.fill("#43A047")
    expect(await save(page, "Mentés és vissza", "PUT")).toBe(200)

    const row = await rowInList(page, shortName)
    await expect(row).toContainText("#43A047")
    await row.getByRole("link", { name: "Szerkesztés" }).click()
    await expect(name).toHaveValue(shortName)
    await deleteOpenLabel(page)
    await expect(await rowInList(page, shortName)).toHaveCount(0)
  })

  test("show the server's refusals at their inputs and keep the form", async ({
    page,
  }) => {
    const { name, color } = inputs(page)
    await signIn(page)
    await page.goto("/admin/labels/create")

    // A seeded label's name in another case: 409 label.name_taken.
    await name.fill("ALMA")
    await color.fill("#43A047")
    expect(await save(page, "Mentés és vissza", "POST")).toBe(409)
    await expect(name).toHaveAccessibleDescription(
      "Már van „ALMA” nevű címke. A kis- és nagybetűk nem számítanak, ezért válassz másik nevet!"
    )

    await name.fill("a".repeat(65))
    expect(await save(page, "Mentés és vissza", "POST")).toBe(422)
    await expect(name).toHaveAccessibleDescription(
      "Legfeljebb 64 karakter lehet."
    )

    await name.fill("ALMA")
    await color.fill("zöld")
    expect(await save(page, "Mentés és vissza", "POST")).toBe(422)
    await expect(color).toHaveAccessibleDescription(
      "A színt #rrggbb formában kell megadni, például #1E88E5."
    )
    await expect(name).toHaveValue("ALMA")
    expect(new URL(page.url()).pathname).toBe("/admin/labels/create")
  })
})
