/**
 * The colleague forms in a real browser against backend3 (parity COL-02 to
 * COL-04; SHR-07, SHR-09, SHR-15, NEW-06): a colleague created with its
 * awards on two lines, which reach the server and come back as typed, edited
 * into another category with a third award, and brought back from the
 * history; a colleague created with an image, which is replaced, brought
 * back from the history and cleared; an empty form refused in the browser,
 * and a name that is too long refused by the server at its input, in
 * Hungarian. The console guard fails on an image that does not load.
 *
 * It needs the seed account. The colleagues have no trash yet, so each
 * test's colleagues are moved out of the live ones with `psql` when the test
 * ends (`database.ts`): no list shows them. Their image files stay in the
 * E2E media root, as every image of a colleague stays until its permanent
 * delete, which comes with the colleagues' trash; each has a new random
 * name. Every name ends in random characters, and no name or jobs written
 * here holds what the list's tests search for (`colleagues.spec.ts`:
 * „próba”, „igazgató”), so the tests that run beside each other find only
 * their own colleagues.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageField, imageFixture } from "./image-field.ts"

/** The colleagues' endpoint. */
const COLLEAGUES_PATH = "/api/admin/colleagues"

/** The label of the save button that stays on the edit form. */
const GO_ON = "Mentés és szerkesztés"

/** The label of the save button that goes back to the list. */
const BACK = "Mentés és vissza"

// The refusal that the last test provokes; the others get none.
test.use({
  expectedHttpErrors: [
    [{ status: 422, path: COLLEAGUES_PATH }],
    { scope: "test" },
  ],
})

/** The ids of the colleagues that the running test has created. */
let written: number[] = []

test.afterEach(async () => {
  const ids = written
  written = []
  for (const id of ids) {
    await updateOneRow(
      `UPDATE colleagues SET deleted_at = CURRENT_TIMESTAMP WHERE id = ${String(id)} AND deleted_at IS NULL`
    )
  }
})

/**
 * A unique name for a written colleague.
 *
 * @returns the name, which ends in eight random characters.
 */
function writtenColleagueName(): string {
  return `E2E munkatárs ${randomUUID().slice(0, 8)}`
}

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the name's input, the four textareas, and one radio button of the
 *   category by its heading.
 */
function inputs(page: Page) {
  return {
    name: page.getByRole("textbox", { name: /^Név/ }),
    jobs: page.getByRole("textbox", { name: "Beosztás", exact: true }),
    subjects: page.getByRole("textbox", { name: "Tantárgyak", exact: true }),
    roles: page.getByRole("textbox", { name: "Feladatok", exact: true }),
    awards: page.getByRole("textbox", { name: "Kitüntetések", exact: true }),
    category: (heading: string) =>
      page.getByRole("radio", { name: heading, exact: true }),
  }
}

/**
 * Presses a save button and waits for the server's answer. With the keyboard,
 * as in `page-forms.spec.ts`: the notice of a refused save lies over the
 * buttons. A created colleague joins {@link written}.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create and an image, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(COLLEAGUES_PATH) &&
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

test.beforeAll(createMediaRoot)

test.describe("the colleague forms", () => {
  test("create a colleague with two awards, edit it, and bring the first version back from the history", async ({
    page,
  }) => {
    const unique = writtenColleagueName()
    const { name, jobs, subjects, roles, awards, category } = inputs(page)

    await signIn(page)
    const filter = encodeURIComponent(JSON.stringify({ q: unique }))
    await page.goto(`/admin/colleagues?filter=${filter}`)
    await page.getByRole("link", { name: "Új", exact: true }).click()
    await expect(
      page.getByRole("heading", { name: "Munkatárs létrehozása" })
    ).toBeVisible()
    await name.fill(`  ${unique} `)
    await jobs.fill("Osztályfőnök\nMunkaközösség-vezető")
    await subjects.fill("Kémia")
    await category("Tanárok").check()
    await awards.fill("Első díj\nMásodik díj\n")
    // Stored trimmed, with every inner line break (SHR-09, COL-04); the
    // untouched roles are none.
    expect(await save(page, BACK, "POST")).toMatchObject({
      status: 201,
      body: {
        name: unique,
        jobs: "Osztályfőnök\nMunkaközösség-vezető",
        subjects: "Kémia",
        roles: null,
        category: "teachers",
        awards: "Első díj\nMásodik díj",
        image: null,
      },
    })

    // The list is still searched for the new colleague; its edit link opens
    // it with the stored values.
    await expect(page).toHaveURL(/\/admin\/colleagues(\?.*)?$/)
    const rows = page.locator("tbody tr")
    await expect(rows).toHaveCount(1)
    await expect(rows.locator("td").first()).toHaveText(unique)
    await rows.getByRole("link", { name: "Szerkesztés", exact: true }).click()
    await expect(page).toHaveURL(/\/admin\/colleagues\/\d+$/)
    await expect(
      page.getByRole("heading", { name: `Munkatárs szerkesztése: ${unique}` })
    ).toBeVisible()
    await expect(awards).toHaveValue("Első díj\nMásodik díj")
    await expect(category("Tanárok")).toBeChecked()

    // Another category, a third award and a task; the subjects emptied.
    await category("Óraadók").check()
    // To the end of the text: „End” alone goes to the end of the first line.
    await awards.press("ControlOrMeta+End")
    await awards.pressSequentially("\nHarmadik díj")
    await roles.fill("Diákönkormányzat")
    await subjects.fill("")
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: {
        name: unique,
        subjects: null,
        roles: "Diákönkormányzat",
        category: "lecturers",
        awards: "Első díj\nMásodik díj\nHarmadik díj",
      },
    })
    await page.reload()
    await expect(awards).toHaveValue("Első díj\nMásodik díj\nHarmadik díj")
    await expect(category("Óraadók")).toBeChecked()

    // The history names the category by its heading.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    const comparison = page.getByRole("table", {
      name: "Összehasonlítás",
      exact: true,
    })
    // The last two revisions first: the category before and after.
    await expect(
      comparison.getByRole("row").filter({ hasText: "Kategória" }).locator("td")
    ).toHaveText(["Tanárok", "Óraadók"])
    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 1. változat",
      })
      .click()
    await expect(category("Tanárok")).toBeChecked()
    await expect(awards).toHaveValue("Első díj\nMásodik díj")
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: {
        name: unique,
        subjects: "Kémia",
        roles: null,
        category: "teachers",
        awards: "Első díj\nMásodik díj",
      },
    })
    const entry = page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
      .first()
    await expect(entry).toContainText("Visszaállítás egy korábbi változatra")
    await expect(entry).toContainText("3. változat")
    await page.reload()
    await expect(category("Tanárok")).toBeChecked()
    await expect(subjects).toHaveValue("Kémia")
  })

  test("create a colleague with an image, replace it, bring the first one back and clear it", async ({
    page,
  }) => {
    const unique = writtenColleagueName()
    const { name, category } = inputs(page)
    const { field, choose, shown, chooseFile } = imageField(page, "Kép")

    await signIn(page)
    await page.goto("/admin/colleagues/create")
    await name.fill(unique)
    await category("Vezetőség").check()
    await chooseFile(imageFixture("jpeg/camera.jpg"))
    // One save creates the colleague and then uploads the image (COL-03).
    const created = await save(page, GO_ON, "POST")
    expect(created).toMatchObject({ status: 201, body: { image: null } })
    const { id } = created.body as { id: number }
    // Not `expect`, whose five seconds the upload may need for itself.
    await page.waitForURL(`/admin/colleagues/${String(id)}`)
    await expect(shown).toHaveAttribute(
      "src",
      /^\/storage\/colleagues_images\/[0-9a-f]{32}\.jpg$/
    )
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)
    const first = (await shown.getAttribute("src")) ?? ""

    // A GIF, because the debug build needs seconds to optimise a PNG.
    await chooseFile(imageFixture("gif/still.gif"))
    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 200,
      body: { name: unique, image: expect.stringMatching(/\.gif$/) },
    })
    await expect(shown).toHaveAttribute("src", /\.gif$/)
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)

    // The replaced image stays until the colleague's permanent delete, so
    // the history brings it back.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 2. változat",
      })
      .click()
    await expect(shown).toHaveAttribute("src", first)
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { name: unique, category: "management", image: first },
    })
    await page.reload()
    await expect(shown).toHaveAttribute("src", first)
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)

    await field.getByRole("button", { name: "Kép eltávolítása" }).click()
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: { name: unique, image: null },
    })
    await expect(choose).toHaveText("Kép kiválasztása")
    await expect(field.getByRole("img")).toHaveCount(0)
    await page.reload()
    await expect(name).toHaveValue(unique)
    await expect(field.getByRole("img")).toHaveCount(0)
  })

  test("refuse an empty form in the browser, and a name that is too long at its input", async ({
    page,
  }) => {
    const { name, category } = inputs(page)
    let posted = 0
    page.on("request", (request) => {
      if (
        request.method() === "POST" &&
        new URL(request.url()).pathname === COLLEAGUES_PATH
      ) {
        posted += 1
      }
    })

    await signIn(page)
    await page.goto("/admin/colleagues/create")
    await expect(name).toBeVisible()
    // The name and the category are required (SHR-07), before any request.
    await page.getByRole("button", { name: BACK, exact: true }).press("Enter")
    await expect(page.getByText("Kötelező", { exact: true })).toHaveCount(2)
    expect(posted).toBe(0)

    // The server's rule: at most 255 characters, at the input, in Hungarian.
    await name.fill(`${writtenColleagueName()} ${"x".repeat(255)}`)
    await category("Vezetőség").check()
    expect(await save(page, BACK, "POST")).toMatchObject({
      status: 422,
      body: { error: "field_too_long", field: "name", params: { max: 255 } },
    })
    await expect(name).toHaveAccessibleDescription(
      /Legfeljebb 255 karakter lehet\./
    )
    await expect(page).toHaveURL(/\/admin\/colleagues\/create$/)
  })
})
