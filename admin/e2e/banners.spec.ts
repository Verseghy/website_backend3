/**
 * The partner banners, „Partnerbannerek”, in a real browser against backend3
 * (parity NEW-02, NEW-05; ADR 0011 §3, §8, ADR 0015 §5, ADR 0082): a banner
 * created with its image picked from the media library, edited, an earlier
 * version restored, which keeps the banner hidden (ADR 0092), and shown in
 * the list with that image from `/storage`; „Fel” and „Le” in the list's
 * own order; and a banner deleted from the list, brought back with
 * „Visszavonás”, which puts it last, restored from the list's „Lomtár”, and
 * deleted for good from the global trash; and the image of a banner, which
 * the media library neither moves nor deletes, and says so apart from the
 * banner's own link, which it only warns of (parity FILE-01; research:
 * DECISIONS R68 (D314), R70 (D332), R81 (D366)).
 *
 * It needs the seed account, an admin, and writes banners of its own, which
 * it deletes for good after each test. The image of every banner it writes is
 * one file that it writes into the E2E server's media root and never
 * removes, so a banner that an interrupted run left behind still has its
 * image when a later run opens the unsearched list, which „Fel” and „Le”
 * need, and the console guard fails on none. The tests of this file run one
 * at a time: a move counts from the places on screen, which a delete of
 * another test would change under it. No other test writes banners.
 */
import { randomUUID } from "node:crypto"
import { copyFile, mkdir } from "node:fs/promises"
import { fileURLToPath } from "node:url"

import type { Page } from "@playwright/test"

import { expect, expectEditPage, signIn, test } from "./fixtures.ts"
import { expectNewestInHistory } from "./history.ts"
import { imageFixture } from "./image-field.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { closeShownNotice, noticeWith } from "./sonner-notices.ts"

/** The folder below `uploads/` that holds the banners' image. */
const FOLDER = "e2e-partnerbannerek"

/** The image's name in that folder. */
const FILE = "partner logó.png"

/** The image's path in the media library, which a banner stores. */
const IMAGE = `uploads/${FOLDER}/${FILE}`

/** The folder on the disk, below the media root of `config/e2e.yaml`. */
const FOLDER_ON_DISK = fileURLToPath(
  new URL(`../../target/media/e2e/public/uploads/${FOLDER}/`, import.meta.url)
)

/**
 * The global trash with its largest page, so that what other tests delete
 * at the same time does not push this test's rows off it.
 */
const TRASH = "/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC"

/** The ids of the banners that the running test has created. */
let written: number[] = []

test.describe.configure({ mode: "serial" })

test.beforeAll(async () => {
  await mkdir(FOLDER_ON_DISK, { recursive: true })
  await copyFile(imageFixture("png/rgb.png"), `${FOLDER_ON_DISK}${FILE}`)
})

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const headers = { Origin: new URL(page.url()).origin }
  for (const id of ids) {
    const banner = `/api/admin/banners/${String(id)}`
    // `404` for a banner that the test itself moved already.
    const deleted = await page.request.delete(banner, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${banner}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
})

/**
 * A unique alternative text for a written banner, short enough for the
 * list to show it whole (SHR-05).
 *
 * @param rest - what tells it from the test's other banners.
 * @returns the text.
 */
const uniqueAlt = (rest: string) =>
  `E2E partner ${randomUUID().slice(0, 8)} ${rest}`

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/**
 * A banner's row of the list on screen.
 *
 * @param page - the test's page.
 * @param alt - the banner's alternative text.
 * @returns the row.
 */
const rowOf = (page: Page, alt: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: alt, exact: true }) })

/**
 * A banner's place in the list, from 1, as its row shows it.
 *
 * @param page - the test's page, on the list in its own order.
 * @param alt - the banner's alternative text.
 * @returns the place.
 */
async function placeOf(page: Page, alt: string): Promise<number> {
  const text = await rowOf(page, alt)
    .getByText(/^\d+\.$/)
    .textContent()
  return Number.parseInt(text ?? "", 10)
}

/**
 * Creates banners through the API, in order, with the image of
 * {@link IMAGE}.
 *
 * @param page - the signed-in page, whose `fetch` sends the session cookie
 *   and the admin's `Origin`.
 * @param alts - the banners' alternative texts.
 * @param link - what every one of them links to.
 */
async function createBanners(
  page: Page,
  alts: string[],
  link = "/pages/partnereink"
): Promise<void> {
  const created = await page.evaluate(
    async ({ alts, image, link }) => {
      const answers: { status: number; id: number }[] = []
      for (const alt of alts) {
        const response = await fetch("/api/admin/banners", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            image,
            alt,
            link,
            height: null,
            visible: true,
          }),
        })
        answers.push({
          status: response.status,
          id: (await response.json()).id,
        })
      }
      return answers
    },
    { alts, image: IMAGE, link }
  )
  written.push(...created.map(({ id }) => id))
  expect(created.map(({ status }) => status)).toEqual(alts.map(() => 201))
}

/**
 * Deletes a banner with its row's „Törlés” and the question's, and waits
 * until the question has closed, which it does once the server has answered:
 * while it is open, the list is hidden from the page's accessibility tree, so
 * the row would count as gone before the delete.
 *
 * @param page - the test's page, on the list.
 * @param alt - the banner's alternative text.
 * @returns the notice of the delete, still open.
 */
async function deleteFromList(page: Page, alt: string) {
  await rowOf(page, alt)
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", { name: `Törlöd ezt: „${alt}”?` })
  ).toBeVisible()
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog).toHaveCount(0)
  await expect(rowOf(page, alt)).toHaveCount(0)
  return noticeWith(page, "A lomtárba került:")
}

test("an admin creates a banner with an image of the media library, edits it and restores its first version", async ({
  page,
}) => {
  await signIn(page)
  const alt = uniqueAlt("új")
  await page.goto("/admin/banners/create")
  await expect(
    page.getByRole("heading", { name: "Partnerbanner létrehozása" })
  ).toBeVisible()

  await button(page, "Választás a médiatárból").click()
  const picker = page.getByRole("dialog")
  await picker.getByRole("button", { name: FOLDER, exact: true }).click()
  await picker.getByRole("button", { name: new RegExp(`^${FILE}`) }).click()
  await expect(picker).toHaveCount(0)
  await expect(page.getByText(`Fájl: ${IMAGE}`)).toBeVisible()
  // From the admin's own host (ADR 0015 §3); the guard fails a missing one.
  await expect(
    page.getByRole("img", { name: "A kiválasztott kép" })
  ).toHaveAttribute(
    "src",
    `/storage/uploads/${FOLDER}/${encodeURIComponent(FILE)}`
  )

  await page.getByRole("textbox", { name: /^Alternatív szöveg/ }).fill(alt)
  await page.getByRole("textbox", { name: /^Link/ }).fill("/pages/partnereink")
  const created = page.waitForResponse(
    (response) =>
      response.url().endsWith("/api/admin/banners") &&
      response.request().method() === "POST"
  )
  await button(page, "Mentés és szerkesztés").click()
  const answer = await created
  expect(answer.status()).toBe(201)
  const { id } = (await answer.json()) as { id: number }
  written.push(id)
  await expectEditPage(page, new RegExp(`/admin/banners/${String(id)}$`))
  await expect(
    page.getByRole("textbox", { name: /^Alternatív szöveg/ })
  ).toHaveValue(alt)

  // The height takes digits only.
  const height = page.getByRole("textbox", { name: /^Magasság/ })
  await height.fill("12x0")
  await expect(height).toHaveValue("120")
  const visible = page.getByRole("switch", { name: "Látható a honlapon" })
  await visible.click()
  /**
   * Saves the form with „Mentés és szerkesztés” and answers the banner that
   * the server stored.
   */
  const save = async () => {
    const saved = page.waitForResponse(
      (response) =>
        response.url().endsWith(`/api/admin/banners/${String(id)}`) &&
        response.request().method() === "PUT"
    )
    await button(page, "Mentés és szerkesztés").click()
    const answer = await saved
    expect(answer.status()).toBe(200)
    return (await answer.json()) as { height: number | null; visible: boolean }
  }
  expect(await save()).toMatchObject({ height: 120, visible: false })

  // The first version had the image's own height and was shown: the restore
  // brings the height back and keeps the banner hidden, and says so
  // (ADR 0092).
  await button(page, "Előzmények").click()
  await page
    .getByRole("button", {
      name: "Visszaállítás erre a változatra: 1. változat",
    })
    .click()
  await expect(
    page.getByText(
      "Ez a mező a betöltött változatban másként állt, de a mostani értéke maradt: Látható a honlapon."
    )
  ).toBeVisible()
  await expect(height).toHaveValue("")
  await expect(visible).not.toBeChecked()
  expect(await save()).toMatchObject({ height: null, visible: false })
  // The restore wrote revision 3, which the panel reads last.
  await expectNewestInHistory(page, 3)

  const filter = encodeURIComponent(JSON.stringify({ q: alt }))
  await page.goto(`/admin/banners?filter=${filter}`)
  const row = rowOf(page, alt)
  await expect(row).toContainText("Eredeti")
  await expect(row).toContainText("Nem")
  await expect(row.getByRole("img", { name: alt })).toHaveJSProperty(
    "complete",
    true
  )
})

test("„Fel” and „Le” move a banner one place in the list's own order", async ({
  page,
}) => {
  await signIn(page)
  const first = uniqueAlt("első")
  const second = uniqueAlt("második")
  await createBanners(page, [first, second])
  await page.goto("/admin/banners")
  await expect(rowOf(page, second)).toBeVisible()
  const start = await placeOf(page, first)
  expect(await placeOf(page, second)).toBe(start + 1)

  const up = rowOf(page, second).getByRole("button", { name: "Fel" })
  await expect(up).toHaveAttribute(
    "title",
    `„${second}” mozgatása egy hellyel feljebb`
  )
  await up.click()
  await expect
    .poll(() => placeOf(page, second), { timeout: 15_000 })
    .toBe(start)
  expect(await placeOf(page, first)).toBe(start + 1)

  await rowOf(page, second).getByRole("button", { name: "Le" }).click()
  await expect
    .poll(() => placeOf(page, second), { timeout: 15_000 })
    .toBe(start + 1)
  expect(await placeOf(page, first)).toBe(start)

  // Sorted by another column, the rows are no neighbours: no buttons.
  await page
    .getByRole("table")
    .getByRole("button", { name: "Alternatív szöveg", exact: true })
    .click()
  await expect(
    rowOf(page, second).getByRole("button", { name: "Fel" })
  ).toHaveCount(0)
})

test("an admin deletes a banner, undoes it, restores it from the trash and deletes it for good from the global trash", async ({
  page,
}) => {
  await signIn(page)
  const banner = uniqueAlt("lomtár")
  const other = uniqueAlt("marad")
  await createBanners(page, [banner, other])
  await page.goto("/admin/banners")
  await expect(rowOf(page, other)).toBeVisible()

  // „Visszavonás” brings it back last, behind the banner after it.
  const notice = await deleteFromList(page, banner)
  await notice.getByRole("button", { name: "Visszavonás" }).click()
  await expect(page.getByText(`Visszaállítva: „${banner}”.`)).toBeVisible()
  await expect
    .poll(() => placeOf(page, banner), { timeout: 15_000 })
    .toBeGreaterThan(await placeOf(page, other))

  // From the list's „Lomtár”.
  await closeShownNotice(await deleteFromList(page, banner))
  await button(page, "Lomtár").click()
  const trashed = rowOf(page, banner)
  await expect(trashed).toContainText(SEED_ACCOUNT.name)
  await trashed.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(trashed).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(rowOf(page, banner)).toBeVisible()

  // For good, from the global trash, where it is a „Partnerbanner”.
  await deleteFromList(page, banner)
  await page.goto(TRASH)
  const row = rowOf(page, banner)
  await expect(row).toContainText("Partnerbanner")
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", { name: `Végleg törlöd ezt: „${banner}”?` })
  ).toBeVisible()
  await dialog.getByRole("button", { name: "Végleges törlés" }).click()
  await expect(page.getByText(`Véglegesen törölve: „${banner}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
})

test("the media library neither moves nor deletes the image of a banner, and names the banner for it and for its link", async ({
  page,
}) => {
  await signIn(page)
  const banner = uniqueAlt("képe marad")
  // A banner that also links to its own image, on the public website.
  await createBanners(
    page,
    [banner],
    `https://verseghy-gimnazium.net/storage/uploads/${FOLDER}/${encodeURIComponent(FILE)}`
  )
  await page.goto("/admin/banners")
  const place = await placeOf(page, banner)

  await page.goto(`/admin/media?path=uploads/${FOLDER}`)
  const dialog = page.getByRole("dialog")
  await button(page, `Áthelyezés: ${FILE}`).click()
  const reason = dialog.getByRole("status")
  await expect(reason).toContainText(
    "Ezt a fájlt Diáktoll-szám vagy partnerbanner használja"
  )
  await expect(reason).toContainText(
    "Ezek csak hivatkoznak a fájlra, a műveletet nem akadályozzák:"
  )
  await expect(
    reason.getByRole("listitem").filter({ hasText: banner })
  ).toHaveText([
    `Partnerbanner: ${place}. „${banner}”`,
    `Partnerbanner linkje: ${place}. „${banner}”`,
  ])
  // Another folder is open, so only the banner keeps the button off.
  await dialog.getByRole("button", { name: "Vissza a szülőmappába" }).click()
  await expect(dialog).toContainText("Ide kerül: uploads")
  await expect(
    dialog.getByRole("button", { name: "Áthelyezés ide" })
  ).toBeDisabled()
  await page.keyboard.press("Escape")
  await expect(dialog).toHaveCount(0)

  await button(page, `Törlés: ${FILE}`).click()
  await expect(dialog.getByRole("status")).toContainText(banner)
  await expect(
    dialog.getByRole("button", { name: "Törlés", exact: true })
  ).toBeDisabled()
  await page.keyboard.press("Escape")
  await expect(dialog).toHaveCount(0)

  // The server refuses it whatever the dialog shows.
  const moved = await page.request.post("/api/admin/media/move", {
    headers: { Origin: new URL(page.url()).origin },
    data: { path: IMAGE, folder: "uploads" },
  })
  expect(moved.status()).toBe(409)
  const refusal = (await moved.json()) as { error: string }
  expect(refusal.error).toBe("media.named_by_banners")
  await expect(
    page.getByRole("row", { name: new RegExp(`^.*${FILE}`) })
  ).toBeVisible()
})
