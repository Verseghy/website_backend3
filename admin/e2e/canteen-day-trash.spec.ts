/**
 * The canteen day trash in a real browser against backend3 (parity CAN-01,
 * CAN-04, DSH-04, NEW-05; ADR 0011 §3, §6, §8, ADR 0018 §4.1, ADR 0056): a
 * day deleted from its edit page and from the list, brought back with
 * „Visszavonás” and from the trash, and deleted for good by an admin; several
 * days deleted at once and brought back with „Visszavonás”; a day in the
 * global trash, „Lomtár”, under its type and its date, written as on the
 * canteen day screens, brought back from there, and named so in the activity
 * log too; a day in the trash whose date a new day takes, whose restore is
 * refused with the date until that day is gone; and a day in the trash whose
 * dish is deleted too, whose restore is refused with the dish's name until
 * the dish is back, while the dish's permanent delete is refused with the
 * day's date as long as the day exists; and an editor without the `admin`
 * role, as the secretaries who enter the menus are, who deletes, undoes and
 * restores, alone and several at once, and is offered no permanent delete.
 * What every resource's trash shares is tested with the labels
 * (`label-trash.spec.ts`, `trash.spec.ts`).
 *
 * The browser runs in another time zone than Budapest's, New York's, so a
 * screen that turned a calendar day into a `Date` would name the day before.
 *
 * It needs the seed account, an admin, and writes its dishes and days through
 * the API, which it deletes for good after each test, the days first
 * (`written-canteen-days.ts`, `written-dishes.ts`). The E2E database has no
 * second account (ADR 0040), so the editor's test takes the admin's rights
 * out of the answer of `/auth/me`, from which the admin UI decides what to
 * offer, as `dish-trash.spec.ts` does. Its days are random days
 * of 2090 to 2098, after the form's test's (`canteen-day-form.spec.ts`), so
 * they lead the list, which shows the latest day first; every dish's name
 * ends in random characters.
 */
import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import {
  DAYS_PATH,
  purgeCanteenDays,
  randomDay,
  type WrittenDay,
} from "./written-canteen-days.ts"
import { purgeDishes, writtenDishName } from "./written-dishes.ts"

test.use({ timezoneId: "America/New_York" })

/** The admin's path of the canteen day list. */
const LIST = "/admin/canteen_days"

/** The first words of every dish name that this file writes. */
const NAME_START = "E2E lomtár menza"

/** A day's restore that the server refuses. */
const REFUSED_RESTORE = {
  status: 409,
  path: /^\/api\/admin\/canteen-days\/\d+\/restore$/,
}

/** The records that the running test has created, by table. */
let written: { canteen_days: number[]; dishes: number[] } = {
  canteen_days: [],
  dishes: [],
}

test.afterEach(async ({ page }) => {
  const { canteen_days, dishes } = written
  written = { canteen_days: [], dishes: [] }
  // The days first: no day then names the dishes.
  await purgeCanteenDays(page, canteen_days)
  await purgeDishes(page, dishes)
})

/**
 * The headers of a write with the session cookie, which needs the admin's
 * origin (ADR 0044).
 *
 * @param page - the signed-in page, on a page of the admin.
 * @returns the headers.
 */
const writeHeaders = (page: Page) => ({ Origin: new URL(page.url()).origin })

/**
 * Creates a dish through the API, and joins it to {@link written}.
 *
 * @param page - the signed-in page.
 * @param name - its name.
 * @param course - its course.
 * @returns the dish's id.
 */
async function createDish(
  page: Page,
  name: string,
  course: "soup" | "main_dish"
): Promise<number> {
  const response = await page.request.post("/api/admin/dishes", {
    headers: writeHeaders(page),
    data: { name, course },
  })
  expect(response.status(), `POST ${name}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.dishes.push(id)
  return id
}

/**
 * Creates a canteen day through the API, and joins it to {@link written}.
 *
 * @param page - the signed-in page.
 * @param dishIds - its dishes, in their slots.
 * @param date - its day; a random day of 2090 to 2098 by default, and
 *   another one while a test that runs beside it has that day.
 * @returns the day's id and its day.
 */
async function createDay(
  page: Page,
  dishIds: readonly number[],
  date?: WrittenDay
): Promise<{ id: number; day: WrittenDay }> {
  for (let attempt = 0; attempt < 5; attempt += 1) {
    const day = date ?? randomDay(2090, 2098)
    const response = await page.request.post(DAYS_PATH, {
      headers: writeHeaders(page),
      data: { date: day.iso, dish_ids: dishIds },
    })
    if (response.status() === 409 && date === undefined) {
      continue
    }
    expect(response.status(), `POST ${day.iso}`).toBe(201)
    const { id } = (await response.json()) as { id: number }
    written.canteen_days.push(id)
    return { id, day }
  }
  throw new Error("five random days were taken by other tests' days")
}

/**
 * Moves a canteen day to the trash through the API.
 *
 * @param page - the signed-in page.
 * @param id - the day's id.
 */
async function deleteDay(page: Page, id: number): Promise<void> {
  const response = await page.request.delete(`${DAYS_PATH}/${String(id)}`, {
    headers: writeHeaders(page),
  })
  expect(response.status(), `DELETE ${String(id)}`).toBe(200)
}

/**
 * Opens the list of the canteen days, the latest first.
 *
 * The filter is in the address, so that the list does not take the one that
 * it kept from an earlier visit.
 *
 * @param page - the test's page.
 * @param trash - `true` for the days in the trash, `false` for the live ones.
 */
async function openDays(page: Page, trash: boolean): Promise<void> {
  const filter = encodeURIComponent(
    JSON.stringify(trash ? { trashed: true } : {})
  )
  await page.goto(
    `${LIST}?filter=${filter}&order=DESC&page=1&perPage=25&sort=date`
  )
}

/**
 * Opens the list of the live dishes, searched for a name.
 *
 * @param page - the test's page.
 * @param q - the term.
 */
async function openDishes(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/dishes?filter=${filter}`)
}

/**
 * A day's row of the list on screen, by its date in the Hungarian form,
 * which no other row of these lists shows.
 *
 * @param page - the test's page.
 * @param day - the day.
 * @returns the row.
 */
const dayRow = (page: Page, day: WrittenDay) =>
  page.locator("tbody tr").filter({ hasText: day.shown })

/**
 * The row of the list on screen with a cell of exactly that text: a dish's
 * by its name, or a row of the global trash by its label.
 *
 * @param page - the test's page.
 * @param text - the cell's text.
 * @returns the row.
 */
const rowWithCell = (page: Page, text: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: text, exact: true }) })

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/** Every notice on screen. */
const notices = (page: Page) => page.locator("[data-sonner-toast]")

/**
 * Answers the open question of „Törlés” or „Végleges törlés” with yes.
 *
 * @param page - the test's page.
 * @param action - the button's label.
 */
async function confirm(
  page: Page,
  action: "Törlés" | "Végleges törlés" = "Törlés"
): Promise<void> {
  const dialog = page.getByRole("dialog")
  await dialog.getByRole("button", { name: action, exact: true }).click()
  await expect(dialog).toHaveCount(0)
}

/**
 * Expects the notice that says `text`, then closes it and waits until it is
 * gone. A refusal stays until it is closed, and a later step's notice must
 * be the only one of its text on screen.
 *
 * @param page - the test's page.
 * @param text - the notice's whole message, beside which it may offer
 *   „Visszavonás”.
 */
async function closeNotice(page: Page, text: string): Promise<void> {
  const notice = notices(page).filter({ hasText: text })
  await expect(notice).toBeVisible()
  await notice.getByRole("button", { name: "Bezárás", exact: true }).click()
  await expect(notice).toHaveCount(0)
}

/** The toolbar of the selected rows. */
const toolbar = (page: Page) =>
  page.locator('[data-slot="card"]').filter({ hasText: "elem kijelölve" })

/**
 * Writes a soup and a main dish with names that start with `start`.
 *
 * @param page - the signed-in page.
 * @param start - the names' first words after {@link NAME_START}.
 * @returns their names and ids.
 */
async function writeDishes(page: Page, start = "") {
  const soupName = writtenDishName(`${NAME_START}${start} leves`)
  const mainName = writtenDishName(`${NAME_START}${start} főétel`)
  return {
    soupName,
    mainName,
    soup: await createDish(page, soupName, "soup"),
    main: await createDish(page, mainName, "main_dish"),
  }
}

/**
 * Makes the admin UI take the seed account for an editor with
 * `edit canteens` and no role, as a secretary is, whom ADR 0007 §2 gives no
 * permanent delete. The session stays the seed account's, an admin's, so
 * that the days and the dishes still go for good after the test.
 *
 * @param page - the test's page, before the sign-in.
 */
async function playEditor(page: Page): Promise<void> {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const days = (me.access.canteen_days as string[]).filter(
      (action) => action !== "purge"
    )
    const dishes = (me.access.dishes as string[]).filter(
      (action) => action !== "purge"
    )
    expect(days).toContain("restore")
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: [],
        is_admin: false,
        // No `view logs`, so no global trash either.
        access: { ...me.access, canteen_days: days, dishes, trash: [] },
      },
    })
  })
}

test("an admin deletes a day, brings it back twice and deletes it for good", async ({
  page,
}) => {
  await signIn(page)
  const { soupName, soup, main } = await writeDishes(page)
  const { id, day } = await createDay(page, [soup, main])
  const row = dayRow(page, day)

  // From the edit page, and back with the notice's „Visszavonás”.
  await page.goto(`${LIST}/${String(id)}`)
  await expect(
    page.getByRole("heading", { name: `Menzanap szerkesztése: ${day.shown}` })
  ).toBeVisible()
  await button(page, "Törlés").click()
  await confirm(page)
  await expect(
    page.getByText(`A lomtárba került: „${day.shown}”.`)
  ).toBeVisible()
  await expect(page).toHaveURL(new RegExp(`${LIST}(\\?.*)?$`))
  await button(page, "Visszavonás").click()
  await closeNotice(page, `Visszaállítva: „${day.shown}”.`)
  await expect(row).toBeVisible()

  // From the list, and back from the trash, which shows its dishes and who
  // deleted it.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirm(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText(`Leves: ${soupName}`)
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toBeVisible()

  // For good.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirm(page)
  await button(page, "Lomtár").click()
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  await confirm(page, "Végleges törlés")
  await expect(
    page.getByText(`Véglegesen törölve: „${day.shown}”.`)
  ).toBeVisible()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toHaveCount(0)
})

test("an admin deletes several days at once and undoes it", async ({
  page,
}) => {
  await signIn(page)
  const { soup, main } = await writeDishes(page)
  const days: WrittenDay[] = []
  for (let count = 0; count < 3; count += 1) {
    days.push((await createDay(page, [soup, main])).day)
  }

  await openDays(page, false)
  for (const day of days) {
    await dayRow(page, day)
      .getByRole("checkbox", { name: "Sor kijelölése" })
      .click()
  }
  await expect(toolbar(page)).toContainText("3 elem kijelölve")
  await toolbar(page)
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  await expect(
    page
      .getByRole("dialog")
      .getByRole("heading", { name: "Törlöd a kijelölt elemeket (3)?" })
  ).toBeVisible()
  await confirm(page)
  for (const day of days) {
    await expect(dayRow(page, day)).toHaveCount(0)
  }

  // Back come exactly the three that this delete moved.
  await notices(page)
    .filter({ hasText: "3 elem a lomtárba került." })
    .getByRole("button", { name: "Visszavonás" })
    .click()
  await expect(page.getByText("3 elem visszaállítva.")).toBeVisible()
  for (const day of days) {
    await expect(dayRow(page, day)).toBeVisible()
  }
})

test("an editor deletes, undoes and restores days, alone and several at once, and is offered no permanent delete", async ({
  page,
}) => {
  await playEditor(page)
  await signIn(page)
  const { soup, main } = await writeDishes(page)
  const first = await createDay(page, [soup, main])
  const second = await createDay(page, [soup, main])
  const { day } = first
  const row = dayRow(page, day)

  // From the edit page, and back with the notice's „Visszavonás”.
  await page.goto(`${LIST}/${String(first.id)}`)
  await expect(
    page.getByRole("heading", { name: `Menzanap szerkesztése: ${day.shown}` })
  ).toBeVisible()
  await button(page, "Törlés").click()
  await confirm(page)
  await expect(
    page.getByText(`A lomtárba került: „${day.shown}”.`)
  ).toBeVisible()
  await expect(page).toHaveURL(new RegExp(`${LIST}(\\?.*)?$`))
  await button(page, "Visszavonás").click()
  await closeNotice(page, `Visszaállítva: „${day.shown}”.`)
  await expect(row).toBeVisible()

  // From the list, and back from „Lomtár”, which offers only the restore.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirm(page)
  await expect(row).toHaveCount(0)
  await closeNotice(page, `A lomtárba került: „${day.shown}”.`)
  await button(page, "Lomtár").click()
  const restore = row.getByRole("button", { name: "Visszaállítás" })
  await expect(restore).toBeVisible()
  await expect(row.getByRole("button")).toHaveCount(1)
  await restore.click()
  await expect(row).toHaveCount(0)
  await closeNotice(page, `Visszaállítva: „${day.shown}”.`)
  await button(page, "Lomtár").click()

  // Both at once, and back with their notice's „Visszavonás”.
  const both = [first.day, second.day]
  for (const each of both) {
    await dayRow(page, each)
      .getByRole("checkbox", { name: "Sor kijelölése" })
      .click()
  }
  await expect(toolbar(page)).toContainText("2 elem kijelölve")
  await toolbar(page)
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  await confirm(page)
  for (const each of both) {
    await expect(dayRow(page, each)).toHaveCount(0)
  }
  await notices(page)
    .filter({ hasText: "2 elem a lomtárba került." })
    .getByRole("button", { name: "Visszavonás" })
    .click()
  await expect(page.getByText("2 elem visszaállítva.")).toBeVisible()
  for (const each of both) {
    await expect(dayRow(page, each)).toBeVisible()
  }
})

test("the global trash lists a deleted day under its type and its date, and brings it back", async ({
  page,
}) => {
  await signIn(page)
  const { soup, main } = await writeDishes(page)
  const { id, day } = await createDay(page, [soup, main])
  await deleteDay(page, id)

  // The largest page, so that what other tests delete at the same time does
  // not push the row off it. The global trash names a day by its date as
  // ADR 0021 §5 writes one, as the canteen day screens do, while the API
  // sends `YYYY-MM-DD` (research: DECISIONS R66 (D304)).
  await page.goto("/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC")
  const row = rowWithCell(page, day.shown)
  await expect(row).toContainText("Menzanap")
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await expect(page.locator("tbody").getByText(day.iso)).toHaveCount(0)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${day.shown}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)

  await openDays(page, false)
  await expect(dayRow(page, day)).toBeVisible()

  // The activity log names the day's entries the same way.
  const about = encodeURIComponent(
    JSON.stringify({ entity_type: "canteen_days", entity_id: String(id) })
  )
  await page.goto(`/admin/activity?filter=${about}`)
  const entries = page.locator("tbody tr")
  await expect(entries).toHaveCount(3)
  for (const action of [
    "Visszaállítás a lomtárból",
    "Lomtárba helyezés",
    "Létrehozás",
  ]) {
    await expect(entries.filter({ hasText: action })).toContainText(day.shown)
  }
  await expect(page.locator("tbody").getByText(day.iso)).toHaveCount(0)
})

test.describe("a day in the trash whose date a new day takes", () => {
  test.use({
    expectedHttpErrors: [[REFUSED_RESTORE], { scope: "test" }],
  })

  test("frees the date, and comes back only once that day is gone", async ({
    page,
  }) => {
    await signIn(page)
    const { soupName, mainName, soup, main } = await writeDishes(page)
    const otherName = writtenDishName(`${NAME_START} másik főétel`)
    const other = await createDish(page, otherName, "main_dish")
    const { id, day } = await createDay(page, [soup, main])
    await deleteDay(page, id)
    // A day in the trash holds no date (ADR 0018 §4.1).
    const taken = await createDay(page, [soup, other], day)

    await openDays(page, true)
    const trashed = dayRow(page, day)
    await expect(trashed).toContainText(`Főétel: ${mainName}`)
    await trashed.getByRole("button", { name: "Visszaállítás" }).click()
    await closeNotice(
      page,
      `A menzanap nem állítható vissza, mert erre a napra (${day.shown}) már van étlap. Előbb annak a napnak adj másik dátumot, vagy töröld!`
    )
    await expect(trashed).toBeVisible()

    // Once the new day is in the trash too, the first one comes back, and
    // the list of the live days shows it with its own dishes.
    await deleteDay(page, taken.id)
    await page.reload()
    const first = dayRow(page, day).filter({ hasText: mainName })
    await expect(dayRow(page, day).filter({ hasText: otherName })).toBeVisible()
    await first.getByRole("button", { name: "Visszaállítás" }).click()
    await expect(page.getByText(`Visszaállítva: „${day.shown}”.`)).toBeVisible()
    await expect(first).toHaveCount(0)
    await openDays(page, false)
    await expect(dayRow(page, day)).toContainText(`Leves: ${soupName}`)
    await expect(dayRow(page, day)).toContainText(`Főétel: ${mainName}`)
  })
})

test.describe("a day in the trash whose dish is deleted too", () => {
  test.use({
    expectedHttpErrors: [
      [
        REFUSED_RESTORE,
        { status: 409, path: /^\/api\/admin\/dishes\/\d+\/purge$/ },
      ],
      { scope: "test" },
    ],
  })

  test("comes back only after the dish, which goes for good only with the day", async ({
    page,
  }) => {
    await signIn(page)
    const { soupName, soup, main } = await writeDishes(page)
    const { id, day } = await createDay(page, [soup, main])
    await deleteDay(page, id)

    // A live day would hold the dish back (`dish-trash.spec.ts`); a day in
    // the trash does not.
    await openDishes(page, soupName)
    const dish = rowWithCell(page, soupName)
    await dish.getByRole("button", { name: "Törlés", exact: true }).click()
    await confirm(page)
    await closeNotice(page, `A lomtárba került: „${soupName}”.`)
    await expect(dish).toHaveCount(0)

    // The day waits for its dish, which the refusal names.
    await openDays(page, true)
    const trashed = dayRow(page, day)
    await trashed.getByRole("button", { name: "Visszaállítás" }).click()
    await closeNotice(
      page,
      `A menzanap nem állítható vissza, mert az étlapján lomtárban lévő étel szerepel. Előbb állítsd vissza az Ételek lomtárából! Ételek: „${soupName}”`
    )
    await expect(trashed).toBeVisible()

    // The dish goes for good only with the day, which its refusal names
    // (parity DSH-04: the days in the trash count too).
    await openDishes(page, soupName)
    await button(page, "Lomtár").click()
    await dish.getByRole("button", { name: "Végleges törlés" }).click()
    await confirm(page, "Végleges törlés")
    await closeNotice(
      page,
      `Az étel nem törölhető véglegesen, mert 1 menzanap étlapján szerepel, a lomtárban lévőket is számítva. Napok: ${day.shown}`
    )
    await expect(dish).toBeVisible()

    // Back come the dish, and then the day.
    await dish.getByRole("button", { name: "Visszaállítás" }).click()
    await closeNotice(page, `Visszaállítva: „${soupName}”.`)
    await openDays(page, true)
    await trashed.getByRole("button", { name: "Visszaállítás" }).click()
    await expect(page.getByText(`Visszaállítva: „${day.shown}”.`)).toBeVisible()
    await expect(trashed).toHaveCount(0)
    await openDays(page, false)
    await expect(trashed).toContainText(`Leves: ${soupName}`)
  })
})
