/**
 * The dish trash in a real browser against backend3 (parity DSH-01, DSH-04,
 * NEW-05; ADR 0011 §3, §6, §8, ADR 0018 §4.1, ADR 0056): a dish deleted from
 * its edit page and from the list, brought back with „Visszavonás” and from
 * the trash, and deleted for good by an admin; several dishes deleted at once
 * and brought back with „Visszavonás”; a dish in the global trash, „Lomtár”,
 * under its type, brought back from there; the delete of a dish on the menu
 * of a live canteen day refused with the number and the dates of the days,
 * alone and among others; and an editor without the `admin` role, who
 * deletes, undoes and restores, alone and several at once, and is offered no
 * permanent delete. What every resource's trash shares is tested with the
 * labels (`label-trash.spec.ts`, `trash.spec.ts`).
 *
 * It needs the seed account, an admin, and the seed's canteen days
 * (`seed-canteen-days.ts`), and writes dishes of its own through the API,
 * which it deletes for good after each test (`written-dishes.ts`). The refusal
 * is shown with a seeded dish, „Gyümölcsjoghurt”, which a seeded live day
 * uses: a dish on a day that the test saved itself could never be deleted
 * for good, as the canteen days have no trash yet, and the refused delete
 * changes nothing. The refusal of a permanent delete needs a day in the
 * trash, which no screen makes yet; the server's tests cover it
 * (`tests/requests/admin_dishes_trash.rs`). The E2E database has no second
 * account (ADR 0040), so the editor's test takes the admin's rights out of
 * the answer of `/auth/me`, from which the admin UI decides what to offer.
 * Every written name ends in random characters, so the tests that run beside
 * it find only their own dishes.
 */
import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { SEED_CANTEEN_DAYS } from "./seed-canteen-days.ts"
import { purgeDishes, writtenDishName } from "./written-dishes.ts"

/** The first words of every name that this file writes. */
const NAME_START = "E2E lomtár étel"

/** The seeded dish that a seeded live day uses, and only one. */
const USED_DISH = "Gyümölcsjoghurt"

/** The ids of the dishes that the running test has created. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgeDishes(page, ids)
})

/**
 * Creates a soup through the API, and joins it to {@link written}.
 *
 * @param page - the signed-in page.
 * @param name - its name.
 * @returns the dish's id.
 */
async function createDish(page: Page, name: string): Promise<number> {
  const response = await page.request.post("/api/admin/dishes", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { name, course: "soup" },
  })
  expect(response.status(), `POST ${name}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.push(id)
  return id
}

/**
 * A dish's row of the list on screen.
 *
 * @param page - the test's page.
 * @param name - the dish's name.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/**
 * Opens the list of the live dishes, searched for a name.
 *
 * @param page - the test's page.
 * @param q - the term.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/dishes?filter=${filter}`)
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
 * gone.
 *
 * A notice stays 4 seconds, or 10 for a delete's notice with its
 * „Visszavonás”, and longer while the pointer is on it. A test that goes on
 * to delete selected rows closes the notices of its earlier steps first, so
 * that the notice of that delete is the only one with „Visszavonás”.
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
 * Deletes the selected dishes, after the question with their number, and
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
 * Makes the admin UI take the seed account for an editor with
 * `edit canteens` and no role, which ADR 0007 §2 gives no permanent delete.
 * The session stays the seed account's, an admin's, so that the dishes still
 * go for good after the test.
 *
 * @param page - the test's page, before the sign-in.
 */
async function playEditor(page: Page): Promise<void> {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const dishes = (me.access.dishes as string[]).filter(
      (action) => action !== "purge"
    )
    expect(dishes).toContain("restore")
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: [],
        is_admin: false,
        // No `view logs`, so no global trash either.
        access: { ...me.access, dishes, trash: [] },
      },
    })
  })
}

test("an admin deletes a dish, brings it back twice and deletes it for good", async ({
  page,
}) => {
  await signIn(page)
  const name = writtenDishName(NAME_START)
  const id = await createDish(page, name)
  const row = rowOf(page, name)

  // From the edit page, and back with the notice's „Visszavonás”.
  await openList(page, name)
  await row.getByRole("cell", { name, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/dishes/${String(id)}$`))
  // The list's rows have „Törlés” too, until the edit page replaces them.
  await expect(button(page, "Mentés és szerkesztés")).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${name}”.`)).toBeVisible()
  await button(page, "Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${name}”.`)).toBeVisible()

  // From the list, and back from the trash, which says who deleted it.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText(SEED_ACCOUNT.name)
  // The course, as the live list shows it.
  await expect(row).toContainText("Leves")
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
  await expect(page.getByText(`Véglegesen törölve: „${name}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toHaveCount(0)
})

test("an admin deletes several dishes at once and undoes it", async ({
  page,
}) => {
  await signIn(page)
  const start = writtenDishName(NAME_START)
  const names = [`${start} a`, `${start} b`, `${start} c`]
  for (const name of names) {
    await createDish(page, name)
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

test("the global trash lists a deleted dish under its type and brings it back", async ({
  page,
}) => {
  await signIn(page)
  const name = writtenDishName(NAME_START)
  const id = await createDish(page, name)
  const deleted = await page.request.delete(`/api/admin/dishes/${String(id)}`, {
    headers: { Origin: new URL(page.url()).origin },
  })
  expect(deleted.status()).toBe(200)

  // The largest page, so that what other tests delete at the same time does
  // not push the row off it.
  await page.goto("/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC")
  const row = rowOf(page, name)
  await expect(row).toContainText("Étel")
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${name}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)

  await openList(page, name)
  await expect(rowOf(page, name)).toBeVisible()
})

test.describe("a dish on the menu of a live canteen day", () => {
  test.use({
    expectedHttpErrors: [
      [{ status: 409, path: /^\/api\/admin\/dishes\/\d+$/ }],
      { scope: "test" },
    ],
  })

  test("is refused with the number and the dates of the days, alone and among others", async ({
    page,
  }) => {
    // The seed puts the dish on one live day; a later slice may add days,
    // so the number and the dates are read as a pattern. The latest are
    // named first, the seeded one among them while it is one of the five
    // latest (ADR 0021 §5's dates).
    const seeded = SEED_CANTEEN_DAYS.filter(([, , dishes]) =>
      dishes.some(([name]) => name === USED_DISH)
    ).map(([date]) => date.replaceAll("-", ". ") + ".")
    expect(seeded).toEqual(["2026. 03. 30."])
    const day = String.raw`\d{4}\. \d{2}\. \d{2}\.`
    const reason = String.raw`Az étel nem törölhető, mert \d+ menzanap étlapján szerepel\. Előbb válassz ezeken a napokon másik ételt! Napok: ${day}(, ${day})*(, …)?`
    await signIn(page)
    const free = writtenDishName(`${NAME_START} ${USED_DISH}`)
    await createDish(page, free)

    // Alone, from its row: the notice stays until it is closed.
    await openList(page, USED_DISH)
    const used = rowOf(page, USED_DISH)
    await used.getByRole("button", { name: "Törlés", exact: true }).click()
    await confirmDelete(page)
    const notice = page.locator("[data-sonner-toast]")
    await expect(notice).toHaveText(new RegExp(`^${reason}$`))
    await expect(notice).toContainText(seeded[0])
    await notice.getByRole("button", { name: "Bezárás" }).click()
    await expect(notice).toHaveCount(0)
    await expect(used).toBeVisible()

    // Among others: the free one goes, the used one is named with its
    // reason, and „Visszavonás” brings back the one that moved.
    for (const name of [USED_DISH, free]) {
      await rowOf(page, name)
        .getByRole("checkbox", { name: "Sor kijelölése" })
        .click()
    }
    await expect(toolbar(page)).toContainText("2 elem kijelölve")
    await toolbar(page)
      .getByRole("button", { name: "Törlés", exact: true })
      .click()
    await confirmDelete(page)
    await expect(notice.getByRole("listitem")).toHaveText([
      new RegExp(`^Étel: ${USED_DISH} – ${reason}$`),
    ])
    await expect(rowOf(page, free)).toHaveCount(0)
    await expect(used).toBeVisible()
    await notice.getByRole("button", { name: "Visszavonás" }).click()
    await expect(page.getByText(`Visszaállítva: „${free}”.`)).toBeVisible()
    await expect(rowOf(page, free)).toBeVisible()
  })
})

test("an editor deletes, undoes and restores dishes, alone and several at once, and is offered no permanent delete", async ({
  page,
}) => {
  await playEditor(page)
  await signIn(page)
  const start = writtenDishName(NAME_START)
  const names = [`${start} a`, `${start} b`]
  const ids: number[] = []
  for (const name of names) {
    ids.push(await createDish(page, name))
  }
  const [name] = names
  const row = rowOf(page, name)

  // From the edit page, and back with the notice's „Visszavonás”.
  await openList(page, start)
  await row.getByRole("cell", { name, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/dishes/${String(ids[0])}$`))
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
