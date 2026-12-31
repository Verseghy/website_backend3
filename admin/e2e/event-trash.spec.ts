/**
 * The event trash in a real browser against backend3 (parity EVT-01, EVT-04,
 * NEW-05; ADR 0011 §3, §6, §8, ADR 0056): an event deleted from its edit page
 * and from the list, brought back with „Visszavonás”, also before the list has
 * answered for the first time, and from the trash, and deleted for good by an
 * admin; several events deleted at once and brought back with „Visszavonás”;
 * an event in the global trash, „Lomtár”, under its type, brought back from
 * there; and an editor without the `admin` role, who deletes, undoes and
 * restores, alone and several at once, and is offered no permanent delete.
 * What every resource's trash shares is tested with the labels
 * (`label-trash.spec.ts`, `trash.spec.ts`).
 *
 * It needs the seed account, an admin, and writes events of its own through
 * the API, which it deletes for good after each test (`written-events.ts`).
 * The E2E database has no second account (ADR 0040), so the editor's test
 * takes the admin's rights out of the answer of `/auth/me`, from which the
 * admin UI decides what to offer; what the server refuses an editor is in
 * `tests/requests/admin_events_trash.rs`. Every title ends in random
 * characters, so the tests that run beside it find only their own events; no
 * title holds a term that `events.spec.ts` searches for.
 */
import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import {
  closeNotice,
  noticeWith,
  undoDelete,
  undoShownDelete,
} from "./sonner-notices.ts"
import { purgeEvents, writtenEventTitle } from "./written-events.ts"

/** The first words of every title that this file writes. */
const TITLE_START = "E2E lomtár esemény"

/** The ids of the events that the running test has created. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgeEvents(page, ids)
})

/**
 * Creates an event through the API, and joins it to {@link written}.
 *
 * @param page - the signed-in page.
 * @param title - its title.
 * @returns the event's id.
 */
async function createEvent(page: Page, title: string): Promise<number> {
  const response = await page.request.post("/api/admin/events", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: {
      title,
      description: null,
      color: "#1E88E5",
      starts_at: "2026-11-20 08:00:00",
      ends_at: "2026-11-20 09:30:00",
    },
  })
  expect(response.status(), `POST ${title}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.push(id)
  return id
}

/**
 * An event's row of the list on screen.
 *
 * @param page - the test's page.
 * @param title - the event's title.
 * @returns the row.
 */
const rowOf = (page: Page, title: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: title, exact: true }) })

/**
 * Opens the list of the live events, searched for a title.
 *
 * @param page - the test's page.
 * @param q - the term.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/events?filter=${filter}`)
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

/** The toolbar of the selected rows. */
const toolbar = (page: Page) =>
  page.locator('[data-slot="card"]').filter({ hasText: "elem kijelölve" })

/**
 * Selects every row of the list on screen, after the rows of `titles` have
 * shown.
 *
 * @param page - the test's page, on the list.
 * @param titles - the titles of the rows to wait for, all of the list's.
 */
async function selectAll(page: Page, titles: readonly string[]) {
  for (const title of titles) {
    await expect(rowOf(page, title)).toBeVisible()
  }
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  await expect(toolbar(page)).toContainText(`${titles.length} elem kijelölve`)
}

/**
 * Deletes the selected events, after the question with their number, and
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
  return noticeWith(page, `${count} elem a lomtárba került.`)
}

/**
 * Makes the admin UI take the seed account for an editor with `edit events`
 * and no role, which ADR 0007 §2 gives no permanent delete. The session
 * stays the seed account's, an admin's, so that the events still go for good
 * after the test.
 *
 * @param page - the test's page, before the sign-in.
 */
async function playEditor(page: Page): Promise<void> {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const events = (me.access.events as string[]).filter(
      (action) => action !== "purge"
    )
    expect(events).toContain("restore")
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: [],
        is_admin: false,
        // No `view logs`, so no global trash either.
        access: { ...me.access, events, trash: [] },
      },
    })
  })
}

test("an admin deletes an event, brings it back twice and deletes it for good", async ({
  page,
}) => {
  await signIn(page)
  const title = writtenEventTitle(TITLE_START)
  const id = await createEvent(page, title)
  const row = rowOf(page, title)

  // From the edit page, and back with the notice's „Visszavonás”.
  await openList(page, title)
  await row.getByRole("cell", { name: title, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/events/${String(id)}$`))
  // The list's rows have „Törlés” too, until the edit page replaces them.
  await expect(button(page, "Mentés és szerkesztés")).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await undoDelete(page, `A lomtárba került: „${title}”.`)
  await closeNotice(page, `Visszaállítva: „${title}”.`)

  // From the list, and back from the trash, which says who deleted it.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText(SEED_ACCOUNT.name)
  // The start, as the live list shows it.
  await expect(row).toContainText("2026. 11. 20. 08:00")
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toBeVisible()

  // For good.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await button(page, "Lomtár").click()
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Végleges törlés" })
    .click()
  await closeNotice(page, `Véglegesen törölve: „${title}”.`)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toHaveCount(0)
})

/**
 * Holds the first answer to the event list back. The server makes it at once,
 * so it holds what was stored when the page asked; later answers go through.
 *
 * @param page - the test's page, before it opens the list.
 * @returns `made`, how many events the held answer holds, or `undefined`
 *   until the server has made it; `letGo`, which hands it to the page; and
 *   `asked`, how often the page has asked for the list.
 */
async function holdFirstList(page: Page) {
  let requests = 0
  let total: number | undefined
  let letGo!: () => void
  const gate = new Promise<void>((resolve) => {
    letGo = resolve
  })
  await page.route("**/api/admin/events?*", async (route) => {
    requests += 1
    if (requests > 1) {
      await route.continue()
      return
    }
    const response = await route.fetch()
    total = ((await response.json()) as { total: number }).total
    await gate
    await route.fulfill({ response })
  })
  return { made: () => total, letGo, asked: () => requests }
}

test("an event brought back before the list has answered for the first time is in the list", async ({
  page,
}) => {
  await signIn(page)
  const title = writtenEventTitle(TITLE_START)
  const id = await createEvent(page, title)
  await openList(page, title)
  await expect(rowOf(page, title)).toBeVisible()

  // Loaded anew, the admin holds no list, and the delete leads to one that is
  // still searched for the event.
  await page.goto(`/admin/events/${String(id)}`)
  await expect(button(page, "Mentés és szerkesztés")).toBeVisible()
  const list = await holdFirstList(page)
  await button(page, "Törlés").click()
  await confirmDelete(page)
  // Asked while the event is in the trash.
  await expect.poll(list.made).toBe(0)
  await undoDelete(page, `A lomtárba került: „${title}”.`)
  await closeNotice(page, `Visszaállítva: „${title}”.`)
  list.letGo()

  await expect(rowOf(page, title)).toBeVisible()
  expect(list.asked()).toBe(2)
})

test("an admin deletes several events at once and undoes it", async ({
  page,
}) => {
  await signIn(page)
  const start = writtenEventTitle(TITLE_START)
  const titles = [`${start} a`, `${start} b`, `${start} c`]
  for (const title of titles) {
    await createEvent(page, title)
  }

  await openList(page, start)
  await selectAll(page, titles)
  const notice = await deleteSelected(page, 3)
  for (const title of titles) {
    await expect(rowOf(page, title)).toHaveCount(0)
  }

  // Back come exactly the three that this delete moved.
  await undoShownDelete(notice)
  await closeNotice(page, "3 elem visszaállítva.")
  for (const title of titles) {
    await expect(rowOf(page, title)).toBeVisible()
  }
})

test("the global trash lists a deleted event under its type and brings it back", async ({
  page,
}) => {
  await signIn(page)
  const title = writtenEventTitle(TITLE_START)
  const id = await createEvent(page, title)
  const deleted = await page.request.delete(`/api/admin/events/${String(id)}`, {
    headers: { Origin: new URL(page.url()).origin },
  })
  expect(deleted.status()).toBe(200)

  // The largest page, so that what other tests delete at the same time does
  // not push the row off it.
  await page.goto("/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC")
  const row = rowOf(page, title)
  await expect(row).toContainText("Esemény")
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await closeNotice(page, `Visszaállítva: „${title}”.`)
  await expect(row).toHaveCount(0)

  await openList(page, title)
  await expect(rowOf(page, title)).toBeVisible()
})

test("an editor deletes, undoes and restores events, alone and several at once, and is offered no permanent delete", async ({
  page,
}) => {
  await playEditor(page)
  await signIn(page)
  const start = writtenEventTitle(TITLE_START)
  const titles = [`${start} a`, `${start} b`]
  const ids: number[] = []
  for (const title of titles) {
    ids.push(await createEvent(page, title))
  }
  const [title] = titles
  const row = rowOf(page, title)

  // From the edit page, and back with the notice's „Visszavonás”.
  await openList(page, start)
  await row.getByRole("cell", { name: title, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/events/${String(ids[0])}$`))
  await expect(button(page, "Mentés és szerkesztés")).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await undoDelete(page, `A lomtárba került: „${title}”.`)
  await closeNotice(page, `Visszaállítva: „${title}”.`)

  // From the list, and back from „Lomtár”, which offers only the restore.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await closeNotice(page, `A lomtárba került: „${title}”.`)
  await button(page, "Lomtár").click()
  const restore = row.getByRole("button", { name: "Visszaállítás" })
  await expect(restore).toBeVisible()
  await expect(row.getByRole("button")).toHaveCount(1)
  await restore.click()
  await expect(row).toHaveCount(0)
  await closeNotice(page, `Visszaállítva: „${title}”.`)
  await button(page, "Lomtár").click()

  // Both at once, and back with their notice's „Visszavonás”.
  await selectAll(page, titles)
  const notice = await deleteSelected(page, 2)
  for (const each of titles) {
    await expect(rowOf(page, each)).toHaveCount(0)
  }
  await undoShownDelete(notice)
  await closeNotice(page, "2 elem visszaállítva.")
  for (const each of titles) {
    await expect(rowOf(page, each)).toBeVisible()
  }
})
