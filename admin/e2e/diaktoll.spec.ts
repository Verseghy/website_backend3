/**
 * The Diáktoll issues, „Diáktoll-számok”, in a real browser against backend3
 * (parity NEW-04; ADR 0011 §6, §8, ADR 0019 §5): an issue created with its
 * PDF and its cover picked from the media library, a file that is named
 * `.pdf` but holds no PDF refused at the PDF, and an issue deleted from its
 * edit page and from the list, brought back, and deleted for good, which
 * leaves its files in the library. What every resource's trash shares is
 * tested with the labels (`label-trash.spec.ts`).
 *
 * It needs the seed account, an admin. Each test writes its files into a
 * folder of its own below `uploads/diaktoll` of the E2E server's media root
 * (`config/e2e.yaml`), and issues of its own, which `afterEach` deletes for
 * good, the folder after them. The list is opened only searched for a
 * test's own title, so that the issues of other runs stay out of it.
 */
import { randomUUID } from "node:crypto"
import { copyFile, mkdir, rm, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { imageFixture } from "./image-field.ts"

/** The issues' folder of the E2E server's media library. */
const DIAKTOLL = fileURLToPath(
  new URL("../../target/media/e2e/public/uploads/diaktoll/", import.meta.url)
)

/** The issues' path below the admin API. */
const ISSUES_PATH = "/api/admin/diaktoll-issues"

/**
 * The first bytes of an invented PDF: the server reads no more of it
 * (`domain::library_refs::pdf_content`).
 */
const PDF_BYTES = "%PDF-1.7\n% invented for the E2E test\n"

/** What the running test wrote. */
let written: { ids: number[]; folder: string | undefined } = {
  ids: [],
  folder: undefined,
}

test.afterEach(async ({ page }) => {
  const { ids, folder } = written
  written = { ids: [], folder: undefined }
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    // `404` for an issue that the test itself moved already.
    const deleted = await page.request.delete(`${ISSUES_PATH}/${id}`, {
      headers,
    })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${ISSUES_PATH}/${id}/purge`, {
      headers,
    })
    expect([204, 404]).toContain(purged.status())
  }
  if (folder !== undefined) {
    await rm(path.join(DIAKTOLL, folder), { recursive: true, force: true })
  }
})

/**
 * Writes the test's folder of the library, with a PDF, a file named `.pdf`
 * that holds text, and a cover image.
 *
 * @returns the folder's name and the files' paths in the library.
 */
async function writeFiles() {
  const folder = `e2e-${randomUUID().slice(0, 8)}`
  written.folder = folder
  const dir = path.join(DIAKTOLL, folder)
  await mkdir(dir, { recursive: true })
  await writeFile(path.join(dir, "szam.pdf"), PDF_BYTES)
  await writeFile(path.join(dir, "szoveg.pdf"), "invented text, no PDF")
  await copyFile(imageFixture("png/rgb.png"), path.join(dir, "borito.png"))
  const library = `uploads/diaktoll/${folder}`
  return {
    folder,
    pdf: `${library}/szam.pdf`,
    text: `${library}/szoveg.pdf`,
    cover: `${library}/borito.png`,
  }
}

/**
 * A unique title for a written issue.
 *
 * @returns the title, which ends in eight random characters.
 */
const writtenTitle = () => `E2E Diáktoll ${randomUUID().slice(0, 8)}`

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the title and day inputs and the groups of the two files.
 */
function inputs(page: Page) {
  return {
    title: page.getByRole("textbox", { name: /^Cím/ }),
    date: page.getByRole("textbox", { name: /^Dátum/ }),
    pdf: page.getByRole("group", { name: /^PDF-fájl/ }),
    cover: page.getByRole("group", { name: /^Borítókép/ }),
  }
}

/**
 * Picks a file of the test's folder with a file field's picker, which opens
 * on `uploads/diaktoll`.
 *
 * @param page - the test's page.
 * @param field - the file field's group.
 * @param folder - the test's folder.
 * @param name - the file's name.
 */
async function pick(
  page: Page,
  field: ReturnType<typeof inputs>["pdf"],
  folder: string,
  name: string
): Promise<void> {
  await field.getByRole("button", { name: /a médiatárból$/ }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog.getByText("Mappa: uploads/diaktoll")).toBeVisible()
  await dialog.getByRole("button", { name: new RegExp(`^${folder}`) }).click()
  await dialog.getByRole("button", { name: new RegExp(`^${name}`) }).click()
  await expect(dialog).toHaveCount(0)
}

/**
 * Presses „Mentés és szerkesztés” on the create page and waits for the
 * server's answer and, after a create, for the edit page's read of the new
 * issue, which a test must not outlive (`afterEach` deletes it).
 *
 * @param page - the test's page.
 * @returns the answer's status and body.
 */
async function saveAndEdit(page: Page) {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === ISSUES_PATH &&
      response.request().method() === "POST"
  )
  // With the keyboard: the notice of a refused save lies over the buttons.
  await page
    .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
    .press("Enter")
  const response = await answer
  const body = (await response.json()) as { id?: number }
  if (response.status() === 201 && body.id !== undefined) {
    written.ids.push(body.id)
    const read = page.waitForResponse(
      (reply) =>
        new URL(reply.url()).pathname === `${ISSUES_PATH}/${body.id}` &&
        reply.request().method() === "GET" &&
        reply.status() === 200
    )
    await expect(page).toHaveURL(
      new RegExp(`/admin/diaktoll_issues/${String(body.id)}$`)
    )
    await read
  }
  return { status: response.status(), body }
}

/**
 * Opens the list of the live issues, searched for a title.
 *
 * @param page - the test's page.
 * @param q - the title.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/diaktoll_issues?filter=${filter}`)
}

/**
 * An issue's row of the list on screen.
 *
 * @param page - the test's page.
 * @param title - the issue's title.
 * @returns the row.
 */
const rowOf = (page: Page, title: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: title, exact: true }) })

/**
 * Answers the open question of „Törlés” or „Végleges törlés” with yes.
 *
 * @param page - the test's page.
 * @param name - the button's label.
 */
async function confirm(page: Page, name: string): Promise<void> {
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name, exact: true }).click()
  await expect(dialog).toHaveCount(0)
}

test("an admin creates an issue with its PDF and cover picked from the media library", async ({
  page,
}) => {
  await signIn(page)
  const files = await writeFiles()
  const title = writtenTitle()
  await page.goto("/admin/diaktoll_issues/create")
  const form = inputs(page)
  await form.title.fill(title)
  await form.date.fill("2021. 11. 15.")
  await pick(page, form.pdf, files.folder, "szam.pdf")
  await expect(form.pdf.getByText(`Fájl: ${files.pdf}`)).toBeVisible()
  await expect(
    form.pdf.getByRole("link", { name: "Megnyitás" })
  ).toHaveAttribute("href", `/storage/${files.pdf}`)
  await pick(page, form.cover, files.folder, "borito.png")
  const cover = form.cover.getByRole("img", { name: "A kiválasztott kép" })
  await expect(cover).toHaveAttribute("src", `/storage/${files.cover}`)
  // The image loaded from the admin's own host (ADR 0015 §3).
  await expect
    .poll(() => cover.evaluate((image: HTMLImageElement) => image.naturalWidth))
    .toBeGreaterThan(0)
  await page.getByRole("switch", { name: "Közzétéve" }).click()

  const { status } = await saveAndEdit(page)
  expect(status).toBe(201)
  await expect(form.title).toHaveValue(title)
  await expect(form.date).toHaveValue("2021. 11. 15.")
  await expect(form.pdf.getByText(`Fájl: ${files.pdf}`)).toBeVisible()

  await openList(page, title)
  const row = rowOf(page, title)
  await expect(row).toContainText("2021. 11. 15.")
  await expect(row).toContainText("Közzétéve")
})

test.describe("a file that holds no PDF", () => {
  test.use({
    expectedHttpErrors: [
      [{ status: 422, path: ISSUES_PATH }],
      { scope: "test" },
    ],
  })

  test("is refused at the PDF, and the issue is saved with a real one", async ({
    page,
  }) => {
    await signIn(page)
    const files = await writeFiles()
    const title = writtenTitle()
    await page.goto("/admin/diaktoll_issues/create")
    const form = inputs(page)
    await form.title.fill(title)
    await form.date.fill("2021. 11. 15.")
    await pick(page, form.pdf, files.folder, "szoveg.pdf")
    expect((await saveAndEdit(page)).status).toBe(422)
    await expect(
      form.pdf.getByText(
        "Ez a fájl nem PDF, csak a neve végződik .pdf-re. Tölts fel egy valódi PDF-fájlt a médiatárba, és azt válaszd!"
      )
    ).toBeVisible()
    await pick(page, form.pdf, files.folder, "szam.pdf")
    expect((await saveAndEdit(page)).status).toBe(201)
  })
})

test("an admin deletes an issue, brings it back twice and deletes it for good, which leaves its files", async ({
  page,
}) => {
  await signIn(page)
  const files = await writeFiles()
  const title = writtenTitle()
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const created = await page.request.post(ISSUES_PATH, {
    headers: { Origin: new URL(page.url()).origin },
    data: {
      title,
      date: "2022-06-18",
      pdf: files.pdf,
      cover_image: files.cover,
      published: false,
    },
  })
  expect(created.status()).toBe(201)
  const { id } = (await created.json()) as { id: number }
  written.ids.push(id)
  const button = (name: string) =>
    page.getByRole("button", { name, exact: true })

  // From the edit page, and back with the notice's „Visszavonás”.
  const row = rowOf(page, title)
  await openList(page, title)
  await expect(row).toContainText("Rejtett")
  await row.getByRole("cell", { name: title, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/diaktoll_issues/${id}$`))
  await button("Törlés").click()
  await confirm(page, "Törlés")
  await expect(page.getByText(`A lomtárba került: „${title}”.`)).toBeVisible()
  await button("Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${title}”.`)).toBeVisible()

  // From the list, and back from the trash.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirm(page, "Törlés")
  await expect(row).toHaveCount(0)
  await button("Lomtár").click()
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(row).toHaveCount(0)
  await button("Lomtár").click()
  await expect(row).toBeVisible()

  // For good: the files belong to the media library, and stay.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirm(page, "Törlés")
  await button("Lomtár").click()
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  await confirm(page, "Végleges törlés")
  await expect(page.getByText(`Véglegesen törölve: „${title}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  for (const file of [files.pdf, files.cover]) {
    expect((await page.request.get(`/storage/${file}`)).status()).toBe(200)
  }
})
