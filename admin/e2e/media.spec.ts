/**
 * The „Médiatár” screen in a real browser against backend3 (parity FILE-01,
 * ADR 0015 §5): browsing, a new folder, „URL másolása”, and the deep link of
 * ADR 0004, `/admin/media?path=uploads/posts`, opened directly and reloaded.
 *
 * The tests write their files straight into the E2E server's media root, as
 * `storage.spec.ts` does: the library has no upload yet. Each works in a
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
