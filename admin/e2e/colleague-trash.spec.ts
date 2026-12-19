/**
 * The colleague trash in a real browser against backend3 (parity COL-01,
 * COL-05, NEW-05, SHR-15; ADR 0011 §3, §5, §6, §8, ADR 0056): a colleague
 * deleted from its edit page and from the list, brought back with
 * „Visszavonás” and from the trash with its image, and deleted for good by an
 * admin, which removes the image's file; several colleagues deleted at once
 * and brought back with „Visszavonás”; a colleague in the global trash,
 * „Lomtár”, under its type and by its id, since the trash shows no person's
 * name there, brought back from there; and an editor without the `admin`
 * role, who deletes, undoes and restores, alone and several at once, and is
 * offered no permanent delete. What every resource's trash shares is tested
 * with the labels (`label-trash.spec.ts`, `trash.spec.ts`).
 *
 * It needs the seed account, an admin, and writes colleagues of its own
 * through the API, which it deletes for good after each test
 * (`written-colleagues.ts`). The E2E database has no second account (ADR
 * 0040), so the editor's test takes the admin's rights out of the answer of
 * `/auth/me`, from which the admin UI decides what to offer; what the server
 * refuses an editor is in `tests/requests/admin_colleagues_trash.rs`. Every
 * name ends in random characters, so the tests that run beside it find only
 * their own colleagues, and the list is opened only searched for them.
 */
import { readFile } from "node:fs/promises"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { purgeColleagues, writtenColleagueName } from "./written-colleagues.ts"

/** The first words of every name that this file writes. */
const NAME_START = "E2E lomtár munkatárs"

/** A written colleague. */
interface Colleague {
  readonly id: number
  readonly name: string
  /** The version that its create answered, which its next save states (ADR 0064). */
  readonly version: string
}

/** The ids of the colleagues that the running test has created. */
let written: number[] = []

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgeColleagues(page, ids)
})

/**
 * Creates a teacher through the API, and joins it to {@link written}.
 *
 * @param page - the signed-in page.
 * @param name - its name, of `writtenColleagueName`.
 * @returns the colleague.
 */
async function createColleague(page: Page, name: string): Promise<Colleague> {
  const response = await page.request.post("/api/admin/colleagues", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { name, category: "teachers" },
  })
  expect(response.status(), `POST ${name}`).toBe(201)
  const { id, version } = (await response.json()) as {
    id: number
    version: string
  }
  written.push(id)
  return { id, name, version }
}

/**
 * Uploads a small GIF as the image of a colleague through the API.
 *
 * @param page - the signed-in page.
 * @param colleague - the colleague, with the version that the upload states
 *   first (ADR 0064).
 * @returns the image's address.
 */
async function uploadImage(
  page: Page,
  { id, version }: Colleague
): Promise<string> {
  const buffer = await readFile(imageFixture("gif/still.gif"))
  const response = await page.request.post(
    `/api/admin/colleagues/${String(id)}/image`,
    {
      headers: { Origin: new URL(page.url()).origin },
      multipart: {
        fields: JSON.stringify({ version }),
        file: { name: "kep.gif", mimeType: "image/gif", buffer },
      },
    }
  )
  expect(response.status(), `POST image of ${String(id)}`).toBe(200)
  const { image } = (await response.json()) as { image: string }
  expect(image).toMatch(/^\/storage\/colleagues_images\/[0-9a-f]{32}\.gif$/)
  return image
}

/**
 * A colleague's row of the list on screen.
 *
 * @param page - the test's page.
 * @param name - the colleague's name.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/**
 * Opens the list of the live colleagues, searched for a term.
 *
 * @param page - the test's page.
 * @param q - the term: a written colleague's name, or the start of several.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/colleagues?filter=${filter}`)
}

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/**
 * Answers the open question of „Törlés” with yes.
 *
 * @param page - the test's page.
 */
async function confirmDelete(page: Page): Promise<void> {
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog).toHaveCount(0)
}

/**
 * Expects the notice that says `text`, then closes it and waits until it is
 * gone, so that the notice of a later delete is the only one with
 * „Visszavonás” (as in `event-trash.spec.ts`).
 *
 * @param page - the test's page.
 * @param text - the notice's message.
 */
async function closeNotice(page: Page, text: string): Promise<void> {
  const notice = page.locator("[data-sonner-toast]").filter({ hasText: text })
  await expect(notice).toBeVisible()
  await notice.getByRole("button", { name: "Bezárás", exact: true }).click()
  await expect(notice).toHaveCount(0)
}

/** The toolbar of the selected rows. */
const toolbar = (page: Page) =>
  page.locator('[data-slot="card"]').filter({ hasText: "elem kijelölve" })

/**
 * Selects every row of the list on screen, after the rows of `names` have
 * shown.
 *
 * @param page - the test's page, on the list.
 * @param names - the names of the rows to wait for, all of the list's.
 */
async function selectAll(page: Page, names: readonly string[]) {
  for (const name of names) {
    await expect(rowOf(page, name)).toBeVisible()
  }
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  await expect(toolbar(page)).toContainText(`${names.length} elem kijelölve`)
}

/**
 * Deletes the selected colleagues, after the question with their number, and
 * returns the notice of the delete.
 *
 * @param page - the test's page, on the list.
 * @param count - how many are selected.
 * @returns the notice, which offers „Visszavonás”.
 */
async function deleteSelected(page: Page, count: number) {
  await toolbar(page)
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", {
      name: `Törlöd a kijelölt elemeket (${count})?`,
    })
  ).toBeVisible()
  await confirmDelete(page)
  return page
    .locator("[data-sonner-toast]")
    .filter({ hasText: `${count} elem a lomtárba került.` })
}

/**
 * Makes the admin UI take the seed account for an editor with `edit
 * colleagues` and no role, which ADR 0007 §2 gives no permanent delete. The
 * session stays the seed account's, an admin's, so that the colleagues still
 * go for good after the test.
 *
 * @param page - the test's page, before the sign-in.
 */
async function playEditor(page: Page): Promise<void> {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const colleagues = (me.access.colleagues as string[]).filter(
      (action) => action !== "purge"
    )
    expect(colleagues).toContain("restore")
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: [],
        is_admin: false,
        // No `view logs`, so no global trash either.
        access: { ...me.access, colleagues, trash: [] },
      },
    })
  })
}

test("an admin deletes a colleague, brings it back twice and deletes it for good, with its image", async ({
  page,
}) => {
  await signIn(page)
  const colleague = await createColleague(
    page,
    writtenColleagueName(NAME_START)
  )
  const { id, name } = colleague
  const image = await uploadImage(page, colleague)
  const imageStatus = async () => (await page.request.get(image)).status()
  const row = rowOf(page, name)

  // From the edit page, and back with the notice's „Visszavonás”.
  await openList(page, name)
  await row.getByRole("cell", { name, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/colleagues/${String(id)}$`))
  // The list's rows have „Törlés” too, until the edit page replaces them.
  await expect(button(page, "Mentés és szerkesztés")).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${name}”.`)).toBeVisible()
  await button(page, "Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${name}”.`)).toBeVisible()

  // From the list, and back from the trash, which says who deleted it and
  // keeps the image.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await expect(row.getByRole("img")).toHaveAttribute("src", image)
  expect(await imageStatus()).toBe(200)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row.getByRole("img")).toHaveAttribute("src", image)
  await expect(row.getByRole("img")).not.toHaveJSProperty("naturalWidth", 0)

  // For good, and the image's file with it (COL-05).
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await button(page, "Lomtár").click()
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Végleges törlés" })
    .click()
  await expect(page.getByText(`Véglegesen törölve: „${name}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  await expect.poll(imageStatus).toBe(404)
  await button(page, "Lomtár").click()
  await expect(row).toHaveCount(0)
})

test("an admin deletes several colleagues at once and undoes it", async ({
  page,
}) => {
  await signIn(page)
  const start = writtenColleagueName(NAME_START)
  const names = [`${start} a`, `${start} b`, `${start} c`]
  for (const name of names) {
    await createColleague(page, name)
  }

  await openList(page, start)
  await selectAll(page, names)
  const notice = await deleteSelected(page, 3)
  for (const name of names) {
    await expect(rowOf(page, name)).toHaveCount(0)
  }

  // Back come exactly the three that this delete moved.
  await notice.getByRole("button", { name: "Visszavonás" }).click()
  await expect(page.getByText("3 elem visszaállítva.")).toBeVisible()
  for (const name of names) {
    await expect(rowOf(page, name)).toBeVisible()
  }
})

test("the global trash lists a deleted colleague under its type, by its id, and brings it back", async ({
  page,
}) => {
  await signIn(page)
  const { id, name } = await createColleague(
    page,
    writtenColleagueName(NAME_START)
  )
  const deleted = await page.request.delete(
    `/api/admin/colleagues/${String(id)}`,
    { headers: { Origin: new URL(page.url()).origin } }
  )
  expect(deleted.status()).toBe(200)

  // The largest page, so that what other tests delete at the same time does
  // not push the row off it. A colleague is a person: the global trash shows
  // the id, never the name (ADR 0011 §5).
  await page.goto("/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC")
  const label = `#${String(id)}`
  const row = rowOf(page, label)
  await expect(row).toContainText("Munkatárs")
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await expect(row).not.toContainText(name)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${label}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)

  await openList(page, name)
  await expect(rowOf(page, name)).toBeVisible()
})

test("an editor deletes, undoes and restores colleagues, alone and several at once, and is offered no permanent delete", async ({
  page,
}) => {
  await playEditor(page)
  await signIn(page)
  const start = writtenColleagueName(NAME_START)
  const names = [`${start} a`, `${start} b`]
  const ids: number[] = []
  for (const name of names) {
    ids.push((await createColleague(page, name)).id)
  }
  const [name] = names
  const row = rowOf(page, name)

  // From the edit page, and back with the notice's „Visszavonás”.
  await openList(page, start)
  await row.getByRole("cell", { name, exact: true }).click()
  await expect(page).toHaveURL(
    new RegExp(`/admin/colleagues/${String(ids[0])}$`)
  )
  await expect(button(page, "Mentés és szerkesztés")).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${name}”.`)).toBeVisible()
  await button(page, "Visszavonás").click()
  await closeNotice(page, `Visszaállítva: „${name}”.`)

  // From the list, and back from „Lomtár”, which offers only the restore.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await closeNotice(page, `A lomtárba került: „${name}”.`)
  await button(page, "Lomtár").click()
  const restore = row.getByRole("button", { name: "Visszaállítás" })
  await expect(restore).toBeVisible()
  await expect(row.getByRole("button")).toHaveCount(1)
  await restore.click()
  await expect(row).toHaveCount(0)
  await closeNotice(page, `Visszaállítva: „${name}”.`)
  await button(page, "Lomtár").click()

  // Both at once, and back with their notice's „Visszavonás”.
  await selectAll(page, names)
  const notice = await deleteSelected(page, 2)
  for (const each of names) {
    await expect(rowOf(page, each)).toHaveCount(0)
  }
  await notice.getByRole("button", { name: "Visszavonás" }).click()
  await expect(page.getByText("2 elem visszaállítva.")).toBeVisible()
  for (const each of names) {
    await expect(rowOf(page, each)).toBeVisible()
  }
})
