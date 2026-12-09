/**
 * The author forms in a real browser against backend3 (parity AUT-02, AUT-03;
 * SHR-09, SHR-18, NEW-06): an author created, its description emptied and
 * brought back from the history, an author created with an image, which is
 * replaced, brought back and cleared, one whose image the server refuses, and
 * the server's refusals at their inputs in Hungarian. The console guard fails
 * on an image that does not load, a preview that the CSP blocks included.
 *
 * It needs the seed account. Each test's author is deleted for good when the
 * test ends (`written-authors.ts`).
 */
import { mkdir, readFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"

import type { FileChooser, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { purgeAuthors, writtenAuthorName } from "./written-authors.ts"

/** The authors' endpoint. */
const AUTHORS_PATH = "/api/admin/authors"

// The refusals that the last two tests provoke; the others get none.
test.use({
  expectedHttpErrors: [
    [
      { status: 422, path: AUTHORS_PATH },
      { status: 422, path: /^\/api\/admin\/authors\/\d+\/image$/ },
    ],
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

/** The ids of the authors that the running test has created. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgeAuthors(page, ids)
})

/**
 * Presses a save button and waits for the server's answer. With the keyboard,
 * as in `post-forms.spec.ts`: the notice of a refused save lies over the
 * buttons, and stays while the mouse is on it. A created author joins
 * {@link written}.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create and an image, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(AUTHORS_PATH) &&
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
 * A file of the image corpus.
 *
 * @param name - its path below `tests/fixtures/images/`.
 * @returns its path on the disk.
 */
function fixture(name: string): string {
  return fileURLToPath(
    new URL(`../../tests/fixtures/images/${name}`, import.meta.url)
  )
}

/**
 * The form's image field.
 *
 * @param page - the test's page.
 * @returns the field, its choose button, the saved image, and `chooseFile`,
 *   which chooses a file through the button, as an editor does.
 */
function imageField(page: Page) {
  const field = page.getByRole("group", { name: "Kép", exact: true })
  const choose = field.getByRole("button", { name: /^Kép (kiv|cser)/ })
  const shown = field.getByRole("img", { name: "A jelenlegi kép" })
  const chosen = field.getByRole("img", { name: "A kiválasztott kép" })
  const chooseFile = async (
    file: Parameters<FileChooser["setFiles"]>[0]
  ): Promise<void> => {
    const dialog = page.waitForEvent("filechooser")
    await choose.click()
    await (await dialog).setFiles(file)
    await expect(chosen).toBeVisible()
    // The preview is a `blob:` address, which the CSP allows.
    await expect(chosen).not.toHaveJSProperty("naturalWidth", 0)
  }
  return { field, choose, shown, chooseFile }
}

/**
 * The media root of `config/e2e.yaml`. An upload fails without it, and a fresh
 * checkout, such as the CI job's, has none.
 */
const MEDIA_ROOT = fileURLToPath(
  new URL("../../target/media/e2e/public/", import.meta.url)
)

test.beforeAll(async () => {
  await mkdir(MEDIA_ROOT, { recursive: true })
})

test.describe("the author forms", () => {
  test("create an author, empty its description and bring it back from the history", async ({
    page,
  }) => {
    const unique = writtenAuthorName()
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

  test("create an author with an image, replace it, bring the first one back and clear it", async ({
    page,
  }) => {
    const unique = writtenAuthorName()
    const { field, choose, shown, chooseFile } = imageField(page)
    const goOn = "Mentés és szerkesztés"

    await signIn(page)
    await page.goto("/admin/authors/create")
    await inputs(page).name.fill(unique)
    await chooseFile(fixture("jpeg/camera.jpg"))
    // One save creates the author and then uploads the image.
    const created = await save(page, goOn, "POST")
    expect(created).toMatchObject({ status: 201, body: { image: null } })
    const { id } = created.body as { id: number }
    // Not `expect`, whose five seconds the upload may need for itself.
    await page.waitForURL(`/admin/authors/${id}`)
    await expect(shown).toHaveAttribute(
      "src",
      /^\/storage\/authors_images\/[0-9a-f]{32}\.jpg$/
    )
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)
    const first = (await shown.getAttribute("src")) ?? ""

    // A GIF, because the debug build needs seconds to optimise a PNG.
    await chooseFile(fixture("gif/still.gif"))
    expect(await save(page, goOn, "POST")).toMatchObject({
      status: 200,
      body: { image: expect.stringMatching(/\.gif$/) },
    })
    await expect(shown).toHaveAttribute("src", /\.gif$/)
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)

    // The first image is still there for a revert.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 2. változat",
      })
      .click()
    await expect(shown).toHaveAttribute("src", first)
    expect(await save(page, goOn, "PUT")).toMatchObject({
      status: 200,
      body: { name: unique, image: first },
    })
    await page.reload()
    await expect(shown).toHaveAttribute("src", first)
    await expect(shown).not.toHaveJSProperty("naturalWidth", 0)

    await field.getByRole("button", { name: "Kép eltávolítása" }).click()
    expect(await save(page, goOn, "PUT")).toMatchObject({
      status: 200,
      body: { name: unique, image: null },
    })
    await expect(choose).toHaveText("Kép kiválasztása")
    await expect(field.getByRole("img")).toHaveCount(0)
  })

  test("go on to a new author whose image the server refuses, and take another there", async ({
    page,
  }) => {
    const unique = writtenAuthorName()
    const { choose, shown, chooseFile } = imageField(page)
    const still = fixture("gif/still.gif")

    await signIn(page)
    await page.goto("/admin/authors/create")
    await inputs(page).name.fill(unique)
    // Only the server reads the content, which is not what the name says.
    await chooseFile({
      name: "kep.png",
      mimeType: "image/png",
      buffer: await readFile(still),
    })
    const created = await save(page, "Mentés és vissza", "POST")
    expect(created.status).toBe(201)
    const { id } = created.body as { id: number }
    const editPage = `/admin/authors/${id}`
    await page.waitForURL(editPage)
    await expect(
      page.getByText(
        /^A mentés sikerült, de a kép feltöltése nem\..* A fájl kiterjesztése \(\.png\)/
      )
    ).toBeVisible()
    await expect(inputs(page).name).toHaveValue(unique)
    await expect(choose).toHaveText("Kép kiválasztása")

    await chooseFile(still)
    expect(await save(page, "Mentés és szerkesztés", "POST")).toMatchObject({
      status: 200,
      body: { id },
    })
    await expect(shown).toHaveAttribute("src", /\.gif$/)
    await expect(page).toHaveURL(editPage)
    // The saves wrote one author.
    const query = new URLSearchParams({ q: unique })
    const found = await page.request.get(`${AUTHORS_PATH}?${query}`)
    expect(await found.json()).toMatchObject({ total: 1 })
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
