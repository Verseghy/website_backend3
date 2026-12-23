/**
 * „Átnevezés” and „Áthelyezés” of the „Médiatár” screen in a real browser
 * against backend3 (parity FILE-01, ADR 0015 §5, "Rename, move"): a file
 * renamed and moved where no post names it, and a file and a folder where a
 * post does, whose warning names the post and says that no link is
 * rewritten, as release 1 rewrites none: the post still names the old
 * address afterwards; and a file whose address an event's description holds,
 * which the event warns of and does not keep (research: DECISIONS R81
 * (D366)).
 *
 * Each test works in a folder of its own below the E2E server's `uploads/`,
 * as `media.spec.ts` does, so they run in parallel. The post that a test
 * writes through the API, with the page's session, is deleted for good
 * after it (`written-posts.ts`), and so is the event (`written-events.ts`).
 */
import { randomUUID } from "node:crypto"
import { mkdir, readFile, rm, stat, writeFile } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { purgeEvents, writtenEventTitle } from "./written-events.ts"
import { purgePosts, writtenPostTitle } from "./written-posts.ts"

/** The E2E server's `uploads/`, below `settings.media.root`. */
const UPLOADS = fileURLToPath(
  new URL("../../target/media/e2e/public/uploads/", import.meta.url)
)

/** A folder name that no other test or run uses. */
let folder: string

/** The ids of the posts that the running test has written. */
let written: number[] = []

/** The ids of the events that the running test has written. */
let writtenEvents: number[] = []

test.beforeAll(createMediaRoot)

test.beforeEach(async () => {
  folder = `áthelyezés teszt ${randomUUID()}`
  await mkdir(path.join(UPLOADS, folder, "archív"), { recursive: true })
  await mkdir(path.join(UPLOADS, folder, "cél"))
  await writeFile(path.join(UPLOADS, folder, "Meghívó 1.pdf"), "invented")
  await writeFile(
    path.join(UPLOADS, folder, "archív", "Program.pdf"),
    "invented"
  )
})

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePosts(page, ids)
  const events = writtenEvents
  writtenEvents = []
  await purgeEvents(page, events)
  await rm(path.join(UPLOADS, folder), { recursive: true })
})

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
 * The address of a file of the test's folder, as the admin's library and
 * the editor's picker write it: each segment percent-encoded.
 *
 * @param below - the file's path below the folder.
 * @returns the root-relative address.
 */
function address(...below: string[]): string {
  return ["/storage/uploads", folder, ...below]
    .map((segment, index) =>
      index === 0 ? segment : encodeURIComponent(segment)
    )
    .join("/")
}

/**
 * Writes a draft through the API whose body links `links`, and notes it for
 * the purge.
 *
 * @param page - the signed-in page.
 * @param links - the addresses that the body links.
 * @returns the draft's title.
 */
async function writeLinkingDraft(
  page: Page,
  links: readonly string[]
): Promise<string> {
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const headers = { Origin: new URL(page.url()).origin }
  const title = writtenPostTitle()
  const fields = {
    title,
    description: null,
    date: "2026-12-01",
    label_ids: [],
    author_id: null,
    color: "#1E88E5",
    featured: false,
    published: false,
  }
  // A new post brings its index image with it (POS-H13).
  const created = await page.request.fetch("/api/admin/posts", {
    method: "POST",
    headers,
    multipart: {
      fields: JSON.stringify(fields),
      file: {
        name: "kep.gif",
        mimeType: "image/gif",
        buffer: await readFile(imageFixture("gif/still.gif")),
      },
    },
  })
  expect(created.status(), "the draft's create").toBe(201)
  const { id, version, index_image, images } = (await created.json()) as {
    id: number
    version: string
    index_image: string | null
    images: string[]
  }
  written.push(id)
  const content = links
    .map((link, index) => `<p><a href="${link}">Melléklet ${index + 1}</a></p>`)
    .join("")
  const saved = await page.request.put(`/api/admin/posts/${id}`, {
    headers,
    data: { ...fields, index_image, images, content, version },
  })
  expect(saved.status(), "the draft's body").toBe(200)
  return title
}

/**
 * The records that the server finds for a path, by title.
 *
 * @param page - the signed-in page.
 * @param below - the path below the test's folder.
 * @returns their titles.
 */
async function referencesOf(page: Page, ...below: string[]) {
  const answer = await page.request.get("/api/admin/media/references", {
    params: { path: ["uploads", folder, ...below].join("/") },
  })
  expect(answer.status()).toBe(200)
  const { data } = (await answer.json()) as { data: { title: string }[] }
  return data.map(({ title }) => title)
}

test("a file that no post names is renamed and moved", async ({ page }) => {
  await signIn(page)
  await page.goto(`/admin/media?path=uploads/${encodeURIComponent(folder)}`)
  const table = page.getByRole("table")
  const dialog = page.getByRole("dialog")

  await page.getByRole("button", { name: "Átnevezés: Meghívó 1.pdf" }).click()
  await expect(dialog).toContainText(
    "Ez a fájl egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepel."
  )
  await expect(dialog).toContainText(
    "A kiterjesztés nem változhat: az új név is „.pdf” végű legyen."
  )
  const name = dialog.getByRole("textbox", { name: "Az új név" })
  await name.fill("Meghívó 2026.pdf")
  await name.press("Enter")
  await expect(page.getByText("Az átnevezés megtörtént.")).toBeVisible()
  await expect(dialog).toBeHidden()
  await expect(
    table.getByRole("row", { name: /Meghívó 2026\.pdf/ })
  ).toBeVisible()
  expect(await exists("Meghívó 2026.pdf")).toBe(true)
  expect(await exists("Meghívó 1.pdf")).toBe(false)

  await page
    .getByRole("button", { name: "Áthelyezés: Meghívó 2026.pdf" })
    .click()
  await expect(dialog).toContainText(
    "Ez a fájl egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepel."
  )
  await expect(
    dialog.getByRole("button", { name: "Áthelyezés ide" })
  ).toBeDisabled()
  await dialog.getByRole("button", { name: "archív" }).click()
  await expect(dialog).toContainText(`Ide kerül: uploads/${folder}/archív`)
  await dialog.getByRole("button", { name: "Áthelyezés ide" }).click()
  await expect(page.getByText("Az áthelyezés megtörtént.")).toBeVisible()
  await expect(table.getByRole("row", { name: /Meghívó 2026/ })).toHaveCount(0)
  expect(await exists("archív", "Meghívó 2026.pdf")).toBe(true)
  expect(await exists("Meghívó 2026.pdf")).toBe(false)
})

test("a file and a folder that a post names are renamed and moved after the warning, and the post keeps its links", async ({
  page,
}) => {
  await signIn(page)
  const title = await writeLinkingDraft(page, [
    address("Meghívó 1.pdf"),
    address("archív", "Program.pdf"),
  ])
  await page.goto(`/admin/media?path=uploads/${encodeURIComponent(folder)}`)
  const table = page.getByRole("table")
  const dialog = page.getByRole("dialog")

  await page.getByRole("button", { name: "Átnevezés: Meghívó 1.pdf" }).click()
  const warning = dialog.getByRole("status")
  await expect(warning).toContainText("Ez a fájl 1 helyen szerepel.")
  await expect(warning.getByRole("listitem")).toHaveText([
    `Bejegyzés: ${title}`,
  ])
  await expect(warning).toContainText("A hivatkozásokat a rendszer nem írja át")
  await dialog
    .getByRole("textbox", { name: "Az új név" })
    .fill("Meghívó 2026.pdf")
  await dialog.getByRole("button", { name: "Átnevezés így is" }).click()
  await expect(page.getByText("Az átnevezés megtörtént.")).toBeVisible()
  await expect(
    table.getByRole("row", { name: /Meghívó 2026\.pdf/ })
  ).toBeVisible()

  await page.getByRole("button", { name: "Áthelyezés: archív" }).click()
  await expect(dialog.getByRole("status")).toContainText(
    "A mappa fájljai 1 helyen szerepelnek."
  )
  // Nothing may go into the moved folder.
  await expect(dialog.getByRole("button", { name: "archív" })).toBeDisabled()
  await dialog.getByRole("button", { name: "cél" }).click()
  await expect(dialog).toContainText(`Ide kerül: uploads/${folder}/cél`)
  await dialog.getByRole("button", { name: "Áthelyezés ide így is" }).click()
  await expect(page.getByText("Az áthelyezés megtörtént.")).toBeVisible()
  await expect(table.getByRole("link", { name: "archív" })).toHaveCount(0)
  expect(await exists("cél", "archív", "Program.pdf")).toBe(true)

  // Release 1 rewrites no link: the post names the old addresses still, so
  // it names a file that is put back at one of them, and none at the new
  // ones. The references read the post's stored body.
  expect(await referencesOf(page, "Meghívó 2026.pdf")).toEqual([])
  expect(await referencesOf(page, "cél", "archív")).toEqual([])
  await writeFile(path.join(UPLOADS, folder, "Meghívó 1.pdf"), "invented")
  expect(await referencesOf(page, "Meghívó 1.pdf")).toEqual([title])
})

test("a file that an event points at is renamed after the warning, which the event does not stop", async ({
  page,
}) => {
  await signIn(page)
  const title = writtenEventTitle()
  const created = await page.request.post("/api/admin/events", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: {
      title,
      description: `Tudnivalók: https://verseghy-gimnazium.net${address("Meghívó 1.pdf")}.`,
      color: "#1E88E5",
      starts_at: "2026-11-20 08:00:00",
      ends_at: "2026-11-20 09:30:00",
    },
  })
  expect(created.status()).toBe(201)
  writtenEvents.push(((await created.json()) as { id: number }).id)

  await page.goto(`/admin/media?path=uploads/${encodeURIComponent(folder)}`)
  await page.getByRole("button", { name: "Átnevezés: Meghívó 1.pdf" }).click()
  const dialog = page.getByRole("dialog")
  const warning = dialog.getByRole("status")
  await expect(warning).toContainText("Ez a fájl 1 helyen szerepel.")
  await expect(warning.getByRole("listitem")).toHaveText([`Esemény: ${title}`])
  await dialog
    .getByRole("textbox", { name: "Az új név" })
    .fill("Meghívó 2026.pdf")
  await dialog.getByRole("button", { name: "Átnevezés így is" }).click()
  await expect(page.getByText("Az átnevezés megtörtént.")).toBeVisible()
  expect(await exists("Meghívó 2026.pdf")).toBe(true)
  expect(await referencesOf(page, "Meghívó 2026.pdf")).toEqual([])
})
