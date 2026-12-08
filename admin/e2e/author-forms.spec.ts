/**
 * The author forms in a real browser against backend3 (parity AUT-02; SHR-09,
 * SHR-18, NEW-06): an author created, its description emptied and brought
 * back from the history, and the server's refusals at their inputs in
 * Hungarian.
 *
 * It needs the seed account. Authors have no trash yet, so the author that a
 * run writes stays in the local E2E database; its name and description hold
 * none of the terms that `authors.spec.ts` searches for. The list is only
 * opened searched for that name: one seeded author has an image that only
 * `authors.spec.ts` writes, and the console guard fails on a missing one.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"

/** The authors' endpoint. */
const AUTHORS_PATH = "/api/admin/authors"

// The refusals that the second test provokes; the first one gets none.
test.use({
  expectedHttpErrors: [
    [{ status: 422, path: AUTHORS_PATH }],
    { scope: "test" },
  ],
})

/**
 * The form's two inputs.
 *
 * @param page - the test's page.
 * @returns the name's input and the description's textarea.
 */
function inputs(page: Page) {
  return {
    name: page.getByRole("textbox", { name: /^Név/ }),
    description: page.getByRole("textbox", { name: /^Rövid leírás/ }),
  }
}

/**
 * Clicks a save button and waits for the server's answer.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(AUTHORS_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).click()
  const response = await answer
  return { status: response.status(), body: (await response.json()) as unknown }
}

test.describe("the author forms", () => {
  test("create an author, empty its description and bring it back from the history", async ({
    page,
  }) => {
    const unique = `E2E próbaszerző ${randomUUID().slice(0, 8)}`
    const text = "Első sor\nMásodik sor"
    const { name, description } = inputs(page)

    await signIn(page)
    const filter = encodeURIComponent(JSON.stringify({ q: unique }))
    await page.goto(`/admin/authors?filter=${filter}`)
    await page.getByRole("link", { name: "Új", exact: true }).click()
    await expect(
      page.getByRole("heading", { name: "Szerző létrehozása" })
    ).toBeVisible()
    await name.fill(`  ${unique} `)
    await description.fill(`${text}\n`)
    // Stored trimmed, with the inner line break (SHR-09).
    expect(await save(page, "Mentés és vissza", "POST")).toMatchObject({
      status: 201,
      body: { name: unique, description: text, image: null },
    })

    // The list is still searched for the new author; a click on the row
    // opens it.
    await expect(page).toHaveURL(/\/admin\/authors(\?.*)?$/)
    const rows = page.locator("tbody tr")
    await expect(rows).toHaveCount(1)
    await rows.getByRole("cell", { name: unique, exact: true }).click()
    await expect(page).toHaveURL(/\/admin\/authors\/\d+$/)
    await expect(description).toHaveValue(text)

    // An emptied description is stored as none.
    await description.fill("")
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { name: unique, description: null },
    })

    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 1. változat",
      })
      .click()
    await expect(description).toHaveValue(text)
    expect(await save(page, "Mentés és szerkesztés", "PUT")).toMatchObject({
      status: 200,
      body: { name: unique, description: text },
    })
    const entry = page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
      .first()
    await expect(entry).toContainText(
      "Visszaállítás egy korábbi változatraRövid leírás3. változat"
    )
    await page.reload()
    await expect(description).toHaveValue(text)
  })

  test("show the server's refusals at their inputs and keep the form", async ({
    page,
  }) => {
    const { name, description } = inputs(page)
    await signIn(page)
    await page.goto("/admin/authors/create")

    // Both too long: the server names the first field only.
    await name.fill("a".repeat(256))
    await description.fill("b".repeat(1025))
    expect((await save(page, "Mentés és vissza", "POST")).status).toBe(422)
    await expect(name).toHaveAccessibleDescription(
      "Legfeljebb 255 karakter lehet."
    )
    await name.fill("E2E próbaszerző")
    expect((await save(page, "Mentés és vissza", "POST")).status).toBe(422)
    await expect(description).toHaveAccessibleDescription(
      "Legfeljebb 1024 karakter lehet."
    )
    await expect(page).toHaveURL(/\/admin\/authors\/create$/)
    await expect(description).toHaveValue("b".repeat(1025))
  })
})
