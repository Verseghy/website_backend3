/**
 * „Törlés” of the „Médiatár” screen and its „Lomtár” view in a real browser
 * against backend3 (parity FILE-01, NEW-05; ADR 0111, ADR 0110): a file
 * deleted and brought back with „Visszavonás”, deleted again and restored
 * from the media trash; a file and a folder ticked and deleted with one
 * question and brought back with one „Visszavonás”; a file that an upload's
 * „Csere” replaced, which the global trash lists as a „Fájl” row and
 * restores once the new file has left its name (research: DECISIONS R42
 * (D191)); and a file deleted for good by the seed account, which has the
 * `admin` role. One question is asked in the low window of a phone, where it
 * does not fit: ten ticked files that a post links to.
 *
 * Each test works in a folder of its own below the E2E server's `uploads/`,
 * as `media.spec.ts` does, so they run in parallel. What a test leaves in
 * the media trash is deleted for good after it, through the API with the
 * page's session, and so is the post that a test writes (`written-posts.ts`).
 *
 * A test finds each notice that it checks with `noticeWith` and closes it
 * once it has checked it (`sonner-notices.ts`): the notice of a restore says
 * the same whether „Visszavonás” or the media trash brought the file back,
 * and a notice stays until the test closes it, so a second one would
 * otherwise come while the first is still on the screen.
 */
import { randomUUID } from "node:crypto"
import { mkdir, readFile, rm, stat, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot } from "./image-field.ts"
import {
  closeNotice,
  closeShownNotice,
  noticeWith,
  undoShownDelete,
} from "./sonner-notices.ts"
import { purgePosts, writeLinkingDraft } from "./written-posts.ts"

/** The E2E server's `uploads/`, below `settings.media.root`. */
const UPLOADS = fileURLToPath(
  new URL("../../target/media/e2e/public/uploads/", import.meta.url)
)

/**
 * The global trash with room for every row of a run, the latest deletion
 * first, as `trash.spec.ts` opens it.
 */
const GLOBAL_TRASH =
  "/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC"

/** A folder name that no other test or run uses. */
let folder: string

/** The signed-in page of the running test, for the clean-up. */
let signedIn: Page | undefined

/** The ids of the posts that the running test has written. */
let written: number[] = []

test.beforeAll(createMediaRoot)

test.beforeEach(async () => {
  folder = `törlés teszt ${randomUUID()}`
  await mkdir(path.join(UPLOADS, folder, "archív"), { recursive: true })
  await writeFile(path.join(UPLOADS, folder, "Meghívó.pdf"), "invented 1")
  await writeFile(path.join(UPLOADS, folder, "Program.pdf"), "invented 2")
  await writeFile(path.join(UPLOADS, folder, "archív", "Régi.pdf"), "invented")
})

test.afterEach(async () => {
  const page = signedIn
  signedIn = undefined
  const posts = written
  written = []
  if (page !== undefined) {
    await purgePosts(page, posts)
    await purgeLeftovers(page)
  }
  await rm(path.join(UPLOADS, folder), { recursive: true })
})

/**
 * Deletes for good what the test left in the media trash.
 *
 * @param page - the signed-in page.
 */
async function purgeLeftovers(page: Page): Promise<void> {
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const headers = { Origin: new URL(page.url()).origin }
  const answer = await page.request.get("/api/admin/media/trash")
  expect(answer.status()).toBe(200)
  const { data } = (await answer.json()) as {
    data: { id: number; path: string }[]
  }
  for (const { id, path: former } of data) {
    if (former.startsWith(`uploads/${folder}/`)) {
      const purged = await page.request.post(`/api/admin/media/${id}/purge`, {
        headers,
      })
      expect(purged.status(), `the purge of ${former}`).toBe(204)
    }
  }
}

/**
 * Whether a path below the test's folder is on the disk.
 *
 * @param below - the path below the folder.
 * @returns `true` when a file or folder is there.
 */
async function exists(...below: string[]): Promise<boolean> {
  return stat(path.join(UPLOADS, folder, ...below)).then(
    () => true,
    () => false
  )
}

/**
 * Signs in and opens the test's folder in the library.
 *
 * @param page - the page.
 */
async function openFolder(page: Page): Promise<void> {
  await signIn(page)
  signedIn = page
  await page.goto(`/admin/media?path=uploads/${encodeURIComponent(folder)}`)
}

/**
 * Deletes one row's entry, which no post names, and returns the delete's
 * notice.
 *
 * @param page - the page, on the entry's folder.
 * @param name - the entry's name.
 * @returns the notice, on the screen, which offers „Visszavonás”; the test
 *   presses that (`undoShownDelete`) or closes the notice
 *   (`closeShownNotice`).
 */
async function deleteRow(page: Page, name: string): Promise<Locator> {
  await page.getByRole("button", { name: `Törlés: ${name}` }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText(
    "Ez a fájl egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepel."
  )
  await dialog.getByRole("button", { name: "Törlés" }).click()
  const notice = noticeWith(
    page,
    `A lomtárba került: „uploads/${folder}/${name}”.`
  )
  await expect(notice).toBeVisible()
  return notice
}

test("a deleted file comes back with „Visszavonás” and from the media trash", async ({
  page,
}) => {
  await openFolder(page)
  const table = page.getByRole("table")
  // The notice of both restores below.
  const restored = `Visszaállítva: „uploads/${folder}/Meghívó.pdf”.`

  const deleted = await deleteRow(page, "Meghívó.pdf")
  await expect(table.getByRole("row", { name: /Meghívó\.pdf/ })).toHaveCount(0)
  expect(await exists("Meghívó.pdf")).toBe(false)
  // „Visszavonás” closes its notice, so that the next delete's notice is
  // the only one of its text.
  await undoShownDelete(deleted)
  await expect(deleted).toHaveCount(0)
  await closeNotice(page, restored)
  await expect(table.getByRole("row", { name: /Meghívó\.pdf/ })).toBeVisible()
  expect(await exists("Meghívó.pdf")).toBe(true)

  await closeShownNotice(await deleteRow(page, "Meghívó.pdf"))
  // The sidebar's „Lomtár” is the global trash.
  await page
    .getByRole("main")
    .getByRole("link", { name: "Lomtár", exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "A médiatár lomtára" })
  ).toBeVisible()
  const row = page
    .getByRole("table")
    .getByRole("row", { name: new RegExp(`${folder}/Meghívó\\.pdf`) })
  await expect(row).toContainText("Próba Adminisztrátor")
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await closeNotice(page, restored)
  await expect(row).toHaveCount(0)
  expect(
    await readFile(path.join(UPLOADS, folder, "Meghívó.pdf"), "utf8")
  ).toBe("invented 1")
})

test("ticked files and a folder go with one question and come back with one „Visszavonás”", async ({
  page,
}) => {
  await openFolder(page)
  const table = page.getByRole("table")
  for (const name of [/archív/, /Meghívó\.pdf/, /Program\.pdf/]) {
    await table.getByRole("row", { name }).getByRole("checkbox").check()
  }
  // The toolbar of the ticked rows, as `label-trash.spec.ts` finds it.
  const toolbar = page
    .locator('[data-slot="card"]')
    .filter({ hasText: "3 elem kijelölve" })
  // What names the entries is read in one request (ADR 0110 §3).
  const reads: string[] = []
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/admin/media/references") {
      reads.push(request.method())
    }
  })
  await toolbar.getByRole("button", { name: "Törlés" }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("A kijelölt elemeket törlöd (3).")
  await expect(dialog).toContainText(
    "A kijelölt elemek egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepelnek."
  )
  expect(reads).toEqual(["POST"])
  await dialog.getByRole("button", { name: "Törlés" }).click()
  const deleted = noticeWith(page, "3 elem a lomtárba került.")
  await expect(deleted).toBeVisible()
  expect(await exists("archív")).toBe(false)
  expect(await exists("Meghívó.pdf")).toBe(false)

  await undoShownDelete(deleted)
  await closeNotice(page, "3 elem visszaállítva.")
  await expect(table.getByRole("row", { name: /Program\.pdf/ })).toBeVisible()
  // The folder comes back whole.
  expect(await exists("archív", "Régi.pdf")).toBe(true)
  expect(await exists("Meghívó.pdf")).toBe(true)
})

test("ten ticked files go from a phone's low window, in which the question does not fit", async ({
  page,
}) => {
  const names = Array.from({ length: 10 }, (_, i) => `Körlevél ${i + 1}.pdf`)
  for (const name of names) {
    await writeFile(path.join(UPLOADS, folder, name), "invented")
  }
  await page.setViewportSize({ width: 390, height: 664 })
  await openFolder(page)
  // The question then has two lists: the files, and the links to each.
  await writeLinkingDraft(
    page,
    written,
    names.map(
      (name) =>
        `/storage/uploads/${encodeURIComponent(folder)}/${encodeURIComponent(name)}`
    )
  )
  const table = page.getByRole("table")
  for (const name of names) {
    await table
      .getByRole("row", { name: new RegExp(name.replace(".", "\\.")) })
      .getByRole("checkbox")
      .check()
  }
  await page
    .locator('[data-slot="card"]')
    .filter({ hasText: "10 elem kijelölve" })
    .getByRole("button", { name: "Törlés" })
    .click()

  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("A kijelölt elemeket törlöd (10).")
  await expect(dialog.getByRole("listitem")).toHaveCount(20)
  await expect(dialog).toBeInViewport({ ratio: 1 })
  await expect(dialog.getByRole("heading", { name: "Törlés" })).toBeInViewport({
    ratio: 1,
  })
  // As a finger does it: the question is moved up until its end is there.
  const remove = dialog.getByRole("button", { name: "Törlés így is" })
  await expect(remove).not.toBeInViewport()
  await dialog.hover()
  await page.mouse.wheel(0, 5000)
  await expect(remove).toBeInViewport({ ratio: 1 })
  await remove.click()
  await closeNotice(page, "10 elem a lomtárba került.")
  await expect(dialog).toHaveCount(0)
  for (const name of names) {
    expect(await exists(name)).toBe(false)
  }
})

test.describe("„Csere”", () => {
  // The upload's name conflict, which the dialog asks about.
  test.use({
    expectedHttpErrors: [
      [{ status: 409, path: "/api/admin/media/files" }],
      { scope: "test" },
    ],
  })

  test("a file that „Csere” replaced is a „Fájl” row of the global trash and comes back once its name is free", async ({
    page,
  }) => {
    await openFolder(page)
    const dialog = page.getByRole("dialog")
    const former = `uploads/${folder}/Meghívó.pdf`
    const replacement = "%PDF-1.7\nthe new invitation"
    await page.getByLabel("Feltöltendő fájlok").setInputFiles({
      name: "Meghívó.pdf",
      mimeType: "application/pdf",
      buffer: Buffer.from(replacement),
    })
    await expect(dialog).toContainText("már van „Meghívó.pdf” nevű fájl")
    await expect(dialog).toContainText(
      "a régi pedig a médiatár lomtárába kerül, ahonnan visszaállítható"
    )
    await dialog.getByRole("button", { name: "Csere", exact: true }).click()
    await expect(dialog).toBeHidden()
    // The URL stays, with the new file.
    expect(
      await readFile(path.join(UPLOADS, folder, "Meghívó.pdf"), "utf8")
    ).toBe(replacement)

    // The sidebar's „Lomtár”, the global trash, lists the old file as a
    // „Fájl” row named by its former path; the newest first, as
    // `trash.spec.ts` reads it. The path is longer than a list cell shows,
    // so the cell holds it whole in its title (`TruncatedTextField`).
    await page
      .locator('[data-sidebar="content"]')
      .getByRole("link", { name: "Lomtár", exact: true })
      .click()
    await expect(page.getByRole("heading", { name: "Lomtár" })).toBeVisible()
    await page.goto(GLOBAL_TRASH)
    const row = page
      .locator("tbody tr")
      .filter({ has: page.getByTitle(former, { exact: true }) })
    await expect(row).toContainText("Fájl")
    await expect(row).toContainText("Próba Adminisztrátor")

    // Its path holds the new file, so its restore is refused.
    await row.getByRole("button", { name: "Visszaállítás" }).click()
    const refused = noticeWith(page, "Nem sikerült visszaállítani:")
    await expect(refused).toContainText(
      `A(z) ${former} helyen most másik elem van.`
    )
    await closeShownNotice(refused)
    await expect(row).toHaveCount(1)

    // Once the new file has another name, the old one comes back.
    await page.goto(`/admin/media?path=uploads/${encodeURIComponent(folder)}`)
    await page.getByRole("button", { name: "Átnevezés: Meghívó.pdf" }).click()
    await expect(dialog).toContainText(
      "Ez a fájl egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepel."
    )
    const name = dialog.getByRole("textbox", { name: "Az új név" })
    await name.fill("Meghívó új.pdf")
    await name.press("Enter")
    await closeNotice(page, "Az átnevezés megtörtént.")
    await page.goto(GLOBAL_TRASH)
    await row.getByRole("button", { name: "Visszaállítás" }).click()
    await closeNotice(page, `Visszaállítva: „${former}”.`)
    await expect(row).toHaveCount(0)
    expect(
      await readFile(path.join(UPLOADS, folder, "Meghívó.pdf"), "utf8")
    ).toBe("invented 1")
    expect(
      await readFile(path.join(UPLOADS, folder, "Meghívó új.pdf"), "utf8")
    ).toBe(replacement)
  })
})

test("the admin deletes an item of the media trash for good", async ({
  page,
}) => {
  await openFolder(page)
  await closeShownNotice(await deleteRow(page, "Program.pdf"))
  // The sidebar's „Lomtár” is the global trash.
  await page
    .getByRole("main")
    .getByRole("link", { name: "Lomtár", exact: true })
    .click()
  const row = page
    .getByRole("table")
    .getByRole("row", { name: new RegExp(`${folder}/Program\\.pdf`) })
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText(
    `Végleg törlöd ezt: „uploads/${folder}/Program.pdf”?`
  )
  await dialog.getByRole("button", { name: "Végleges törlés" }).click()
  await closeNotice(
    page,
    `Véglegesen törölve: „uploads/${folder}/Program.pdf”.`
  )
  await expect(row).toHaveCount(0)
  expect(await exists("Program.pdf")).toBe(false)
})
