/**
 * The „Médiatár” screen in a real browser against backend3 (parity FILE-01,
 * ADR 0015 §5): browsing, a new folder, „URL másolása”, the upload by button
 * and by drag and drop with its name conflict (§6), and the deep link of
 * ADR 0004, `/admin/media?path=uploads/posts`, opened directly and reloaded.
 *
 * The tests write the files they start from straight into the E2E server's
 * media root, as `storage.spec.ts` does. Each works in a
 * folder of its own, so they run in parallel; `uploads/posts` is shared and
 * stays. The server also serves `/storage`, and its `public_site_url` is
 * its own address (`config/e2e.yaml`), so a copied URL opens the file.
 */
import { randomUUID } from "node:crypto"
import { mkdir, rm, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import { expect, signIn, test } from "./fixtures.ts"

/** The E2E server's `uploads/`, below `settings.media.root`. */
const UPLOADS = fileURLToPath(
  new URL("../../target/media/e2e/public/uploads/", import.meta.url)
)

/** A folder name that no other test or run uses. */
let folder: string

test.beforeEach(async () => {
  folder = `médiatár teszt ${randomUUID()}`
  await mkdir(path.join(UPLOADS, "posts"), { recursive: true })
  await mkdir(path.join(UPLOADS, folder))
  await writeFile(path.join(UPLOADS, folder, "Meghívó 1.pdf"), "invented")
})

test.afterEach(async () => {
  await rm(path.join(UPLOADS, folder), { recursive: true })
})

test("the media library browses, creates a folder and copies a working URL", async ({
  page,
  context,
  request,
}) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"])
  await signIn(page)
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name: "Médiatár", exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "Médiatár", exact: true })
  ).toBeVisible()

  const table = page.getByRole("table")
  await table.getByRole("link", { name: folder }).click()
  await expect(
    table.getByRole("row", { name: /Meghívó 1\.pdf/ })
  ).toContainText("8 B")

  await page.getByRole("button", { name: "Új mappa" }).click()
  const name = page.getByRole("textbox", { name: "A mappa neve" })
  await name.fill("Őszi képek")
  await name.press("Enter")
  await expect(page.getByText("A mappa elkészült.")).toBeVisible()
  await table.getByRole("link", { name: "Őszi képek" }).click()
  await expect(page).toHaveURL(
    (url) => url.searchParams.get("path") === `uploads/${folder}/Őszi képek`
  )
  await page.goBack()

  await page
    .getByRole("button", { name: "URL másolása: Meghívó 1.pdf" })
    .click()
  await expect(page.getByText("Az URL a vágólapra került.")).toBeVisible()
  const copied = await page.evaluate(() => navigator.clipboard.readText())
  expect(copied).toBe(
    `http://localhost:5150/storage/uploads/${encodeURIComponent(folder)}/Megh%C3%ADv%C3%B3%201.pdf`
  )
  const answer = await request.get(copied)
  expect(answer.status()).toBe(200)
  expect(await answer.text()).toBe("invented")
})

test.describe("an upload", () => {
  // The name conflict, which the dialog asks about, and a refused file.
  test.use({
    expectedHttpErrors: [
      [
        { status: 409, path: "/api/admin/media/files" },
        { status: 422, path: "/api/admin/media/files" },
      ],
      { scope: "test" },
    ],
  })

  test("stores files, keeps both or replaces, and never overwrites unasked", async ({
    page,
    request,
  }) => {
    const pdf = (text: string) => `%PDF-1.7\n${text}`
    const file = (name: string, text: string) => ({
      name,
      mimeType: "application/pdf",
      buffer: Buffer.from(pdf(text)),
    })
    const served = async (name: string) => {
      const answer = await request.get(
        `/storage/uploads/${encodeURIComponent(folder)}/${encodeURIComponent(name)}`
      )
      return answer.ok() ? answer.text() : answer.status()
    }
    await signIn(page)
    await page.goto(`/admin/media?path=uploads/${encodeURIComponent(folder)}`)
    const input = page.getByLabel("Feltöltendő fájlok")
    const table = page.getByRole("table")
    const dialog = page.getByRole("dialog")

    const chooser = page.waitForEvent("filechooser")
    await page.getByRole("button", { name: "Feltöltés", exact: true }).click()
    await (
      await chooser
    ).setFiles([file("Órarend.pdf", "1"), file("b.pdf", "b")])
    await expect(page.getByText("2 fájl feltöltve.")).toBeVisible()
    await expect(table.getByRole("row", { name: /Órarend\.pdf/ })).toBeVisible()
    expect(await served("Órarend.pdf")).toBe(pdf("1"))

    // Nothing is overwritten before the editor has answered.
    await input.setInputFiles(file("Órarend.pdf", "2"))
    await expect(dialog).toContainText("már van „Órarend.pdf” nevű fájl")
    expect(await served("Órarend.pdf")).toBe(pdf("1"))
    await dialog.getByRole("button", { name: "Mindkettő megtartása" }).click()
    await expect(
      table.getByRole("row", { name: /Órarend \(1\)\.pdf/ })
    ).toBeVisible()
    expect(await served("Órarend (1).pdf")).toBe(pdf("2"))

    await input.setInputFiles(file("Órarend.pdf", "3"))
    await dialog.getByRole("button", { name: "Csere", exact: true }).click()
    await expect(dialog).toBeHidden()
    // The URL stays.
    expect(await served("Órarend.pdf")).toBe(pdf("3"))
    expect(await served("Órarend (1).pdf")).toBe(pdf("2"))

    // Dropped, as a browser hands it over; the second is no Word document.
    const dropped = await page.evaluateHandle((text) => {
      const data = new DataTransfer()
      data.items.add(new File([text], "húzott.pdf"))
      data.items.add(new File([text], "nem word.docx"))
      return data
    }, pdf("4"))
    await page.dispatchEvent("body", "drop", { dataTransfer: dropped })
    await expect(dialog).toContainText("A fájltípus nem engedélyezett.")
    await dialog.getByRole("button", { name: "Bezárás" }).click()
    await expect(table.getByRole("row", { name: /húzott\.pdf/ })).toBeVisible()
    expect(await served("húzott.pdf")).toBe(pdf("4"))
    expect(await served("nem word.docx")).toBe(404)
  })
})

test("a folder's address opens directly and survives a reload (ADR 0004)", async ({
  page,
}) => {
  await signIn(page)
  const current = page
    .getByRole("navigation", { name: "Mappák" })
    .locator('a[aria-current="page"]')
  const response = await page.goto("/admin/media?path=uploads/posts")
  expect(response?.status()).toBe(200)
  await expect(current).toHaveText("posts")
  await page.reload()
  await expect(current).toHaveText("posts")
  await expect(page).toHaveURL(/\/admin\/media\?path=uploads\/posts$/)
  await expect(
    page.getByRole("heading", { name: "Médiatár", exact: true })
  ).toBeVisible()
})
