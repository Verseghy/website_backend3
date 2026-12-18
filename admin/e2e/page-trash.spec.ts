/**
 * The page trash and the menu items that link a page, in a real browser
 * against backend3 (parity PAGE-01, NEW-05, MENU-01; ADR 0011 §3, §6, §8,
 * ADR 0018 §2.1, §2.5; ADR 0056): a page deleted from its edit page and from
 * the list, brought back with „Visszavonás” and from the trash, and deleted
 * for good by an admin; several pages deleted at once, of which the one that
 * a menu item links is refused by the item's name, and brought back with
 * „Visszavonás”; an editor without the `admin` role, who deletes, undoes and
 * restores, alone and several at once, and is offered no permanent delete; a
 * restore refused while a live page has the slug, which names that page;
 * and a page that a menu item links: „Van” in the „Menüpont” column, left
 * out by „Nincs menüpontja”, a delete refused with the item's name, and
 * hidden after the warning that names the item and the item under it. What
 * every resource's trash shares is tested with the labels
 * (`label-trash.spec.ts`).
 *
 * It needs the seed account, an admin, and writes pages of its own, which it
 * deletes for good after each test (`written-pages.ts`), and menu items,
 * which it turns into internal links and moves to the trash with `psql`
 * first (`database.ts`), as the menu has no trash yet: the items take no
 * place in the menu, and the page may go. The E2E database has no second
 * account (ADR 0040), so the editor's test takes the admin's rights out of
 * the answer of `/auth/me`, from which the admin UI decides what to offer;
 * what the server refuses an editor is in
 * `tests/requests/admin_pages_trash.rs`. Every title and name ends in
 * random characters, so the tests that run beside it find only their own
 * records; no title holds a term that `pages.spec.ts` searches for.
 */
import type { Page } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { purgePages, writtenPage } from "./written-pages.ts"

/** The first words of every title that this file writes. */
const TITLE_START = "E2E szemetes oldal"

/** The ids of the pages that the running test has created. */
let written: number[] = []

/** The ids of the menu items that the running test has created. */
let writtenItems: number[] = []

test.afterEach(async ({ page }) => {
  const [ids, items] = [written, writtenItems]
  written = []
  writtenItems = []
  // The items first: a page that an item refers to cannot go for good.
  for (const id of items) {
    await updateOneRow(
      `UPDATE menu_items SET kind = 'internal_link', page_id = NULL, link = '/e2e', deleted_at = CURRENT_TIMESTAMP WHERE id = ${String(id)}`
    )
  }
  await purgePages(page, ids)
})

/**
 * Sends a write of the admin API with the page's session.
 *
 * @param page - the signed-in page.
 * @param path - the path below `/api/admin`.
 * @param data - the JSON body.
 * @returns the answer's JSON.
 */
async function post(page: Page, path: string, data: object) {
  const response = await page.request.post(`/api/admin${path}`, {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data,
  })
  expect(response.status(), `POST ${path}`).toBe(201)
  return (await response.json()) as { id: number }
}

/**
 * Creates a published page through the API, and joins it to
 * {@link written}.
 *
 * @param page - the signed-in page.
 * @param title - its title.
 * @param slug - its slug, or `null` to have the server make it.
 * @returns the page's id.
 */
async function createPage(
  page: Page,
  title: string,
  slug: string | null = null
): Promise<number> {
  const data = { title, slug, internal_note: null, seo_description: null }
  const { id } = await post(page, "/pages", { ...data, published: true })
  written.push(id)
  return id
}

/**
 * A page's row of the list on screen.
 *
 * @param page - the test's page.
 * @param title - the page's title.
 * @returns the row.
 */
const rowOf = (page: Page, title: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: title, exact: true }) })

/**
 * Opens the list of the live pages, searched for a title.
 *
 * @param page - the test's page.
 * @param q - the term.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/pages?filter=${filter}`)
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
 * Notices and the toolbar of the selected rows share the bottom centre. A
 * notice stays 4 seconds, or 10 for a delete's notice with its
 * „Visszavonás”, and longer while the pointer is on it. A test that goes on
 * to delete selected rows closes the notices of its earlier steps first, so
 * that no notice is open when it clicks the toolbar's „Törlés” and the
 * notice of that delete is the only one with „Visszavonás”.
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

/**
 * Creates a top-level menu item that links a page, and joins it to
 * {@link writtenItems}.
 *
 * @param page - the signed-in page.
 * @param title - the page's title, whose random end the item's name takes.
 * @param id - the page's id.
 * @returns the item's id and name.
 */
async function linkPage(page: Page, title: string, id: number) {
  const name = `E2E menüpont ${title.slice(-8)}`
  const item = await post(page, "/menu-items", {
    name,
    kind: "page_link",
    page_id: id,
    link: null,
    parent_id: null,
  })
  writtenItems.push(item.id)
  return { id: item.id, name }
}

/** The reason that the server gives for a delete that one item refuses. */
const refusedFor = (name: string) =>
  `Az oldal nem törölhető, mert 1 menüpont mutat rá. Előbb az Információk menüben válassz ezekhez a menüpontokhoz másik oldalt! Menüpontok: „${name}”`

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
 * Deletes the selected pages, after the question with their number.
 *
 * @param page - the test's page, on the list.
 * @param count - how many are selected.
 */
async function deleteSelected(page: Page, count: number): Promise<void> {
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
}

/**
 * Makes the admin UI take the seed account for an editor with `edit pages`
 * as an extra grant and no role, which ADR 0007 §2 gives no permanent
 * delete. The session stays the seed account's, an admin's, so that the
 * pages still go for good after the test.
 *
 * @param page - the test's page, before the sign-in.
 */
async function playEditor(page: Page): Promise<void> {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const pages = (me.access.pages as string[]).filter(
      (action) => action !== "purge"
    )
    expect(pages).toContain("restore")
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: [],
        is_admin: false,
        // No `view logs`, so no global trash either.
        access: { ...me.access, pages, trash: [] },
      },
    })
  })
}

test("an admin deletes a page, brings it back twice and deletes it for good", async ({
  page,
}) => {
  await signIn(page)
  const { title } = writtenPage(TITLE_START)
  const id = await createPage(page, title)
  const row = rowOf(page, title)

  // From the edit page, beside „Megnyitás a honlapon”, and back with the
  // notice's „Visszavonás”.
  await openList(page, title)
  await row.getByRole("cell", { name: title, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/pages/${String(id)}$`))
  await expect(
    page.getByRole("link", { name: "Megnyitás a honlapon" })
  ).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${title}”.`)).toBeVisible()
  await button(page, "Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${title}”.`)).toBeVisible()

  // From the list, and back from the trash.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  // No menu item links it.
  await expect(row.getByText("Nincs", { exact: true })).toBeVisible()

  // For good: no menu item refers to it.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await button(page, "Lomtár").click()
  await row.getByRole("button", { name: "Végleges törlés" }).click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Végleges törlés" })
    .click()
  await expect(page.getByText(`Véglegesen törölve: „${title}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
})

test("an admin deletes several pages at once, hears which one a menu item kept, and undoes it", async ({
  page,
}) => {
  await signIn(page)
  const { title: start } = writtenPage(TITLE_START)
  const titles = [`${start} a`, `${start} b`, `${start} c`]
  const ids: number[] = []
  for (const title of titles) {
    ids.push(await createPage(page, title))
  }
  const [first, linked, last] = titles
  const { name } = await linkPage(page, linked, ids[1])

  await openList(page, start)
  await selectAll(page, titles)
  await deleteSelected(page, 3)
  // ADR 0056: each page goes or stays on its own.
  const notice = page
    .locator("[data-sonner-toast]")
    .filter({ hasText: "2 elem a lomtárba került." })
  await expect(notice.getByRole("listitem")).toHaveText([
    `Oldal: ${linked} – ${refusedFor(name)}`,
  ])
  await expect(rowOf(page, first)).toHaveCount(0)
  await expect(rowOf(page, last)).toHaveCount(0)
  await expect(rowOf(page, linked)).toBeVisible()
  // The refused page stays, and stays selected.
  await expect(toolbar(page)).toContainText("1 elem kijelölve")

  // Back come exactly the two that this delete moved.
  await notice.getByRole("button", { name: "Visszavonás" }).click()
  await expect(page.getByText("2 elem visszaállítva.")).toBeVisible()
  for (const title of titles) {
    await expect(rowOf(page, title)).toBeVisible()
  }
})

test("an editor deletes, undoes and restores pages, alone and several at once, and is offered no permanent delete", async ({
  page,
}) => {
  await playEditor(page)
  await signIn(page)
  const { title: start } = writtenPage(TITLE_START)
  const titles = [`${start} a`, `${start} b`]
  const ids: number[] = []
  for (const title of titles) {
    ids.push(await createPage(page, title))
  }
  const [title] = titles
  const row = rowOf(page, title)

  // From the edit page, and back with the notice's „Visszavonás”.
  await openList(page, start)
  await row.getByRole("cell", { name: title, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/pages/${String(ids[0])}$`))
  // The list's rows have „Törlés” too, until the edit page replaces them.
  await expect(button(page, "Mentés és szerkesztés")).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${title}”.`)).toBeVisible()
  await button(page, "Visszavonás").click()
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
  await deleteSelected(page, 2)
  for (const each of titles) {
    await expect(rowOf(page, each)).toHaveCount(0)
  }
  const notice = page
    .locator("[data-sonner-toast]")
    .filter({ hasText: "2 elem a lomtárba került." })
  await notice.getByRole("button", { name: "Visszavonás" }).click()
  await expect(page.getByText("2 elem visszaállítva.")).toBeVisible()
  for (const each of titles) {
    await expect(rowOf(page, each)).toBeVisible()
  }
})

test.describe("a refused step", () => {
  test.use({
    expectedHttpErrors: [
      [
        { status: 409, path: /^\/api\/admin\/pages\/\d+$/ },
        { status: 409, path: /^\/api\/admin\/pages\/\d+\/restore$/ },
      ],
      { scope: "test" },
    ],
  })

  test("a restore is refused while a live page has the slug, naming that page", async ({
    page,
  }) => {
    await signIn(page)
    const { title, made } = writtenPage(TITLE_START)
    const id = await createPage(page, title)
    const headers = { Origin: new URL(page.url()).origin }
    const deleted = await page.request.delete(`/api/admin/pages/${id}`, {
      headers,
    })
    expect(deleted.status()).toBe(200)
    // A trashed page's slug is free for a new one that types it.
    await createPage(page, `${title} új`, made)

    await openList(page, title)
    await button(page, "Lomtár").click()
    const row = rowOf(page, title)
    await row.getByRole("button", { name: "Visszaállítás" }).click()
    const notice = page.locator("[data-sonner-toast]")
    await expect(notice).toHaveText(
      `Az oldal nem állítható vissza, mert a „${made}” URL-nevet már egy másik oldal használja: „${title} új”. Előbb annak adj másik URL-nevet, vagy töröld!`
    )
    await expect(row).toBeVisible()
  })

  test("a page that a menu item links shows it, is refused by its name, and hides after the warning", async ({
    page,
  }) => {
    await signIn(page)
    const { title } = writtenPage(TITLE_START)
    const id = await createPage(page, title)
    const { id: itemId, name } = await linkPage(page, title, id)
    // An item under it, which leaves the menu with it.
    const childName = `E2E alpont ${title.slice(-8)}`
    const child = await post(page, "/menu-items", {
      name: childName,
      kind: "internal_link",
      page_id: null,
      link: "/e2e",
      parent_id: itemId,
    })
    writtenItems.push(child.id)
    const row = rowOf(page, title)

    // „Menüpont” says that it has one, and „Nincs menüpontja” leaves it out.
    await openList(page, title)
    await expect(row.getByText("Van", { exact: true })).toBeVisible()
    await button(page, "Nincs menüpontja").click()
    await expect(row).toHaveCount(0)
    await button(page, "Nincs menüpontja").click()
    await expect(row).toBeVisible()

    // The delete is refused with the item's name.
    await row.getByRole("button", { name: "Törlés", exact: true }).click()
    await confirmDelete(page)
    const notice = page.locator("[data-sonner-toast]")
    await expect(notice).toHaveText(
      `Az oldal nem törölhető, mert 1 menüpont mutat rá. Előbb az Információk menüben válassz ezekhez a menüpontokhoz másik oldalt! Menüpontok: „${name}”`
    )
    await notice.getByRole("button", { name: "Bezárás" }).click()
    await expect(row).toBeVisible()

    // Hiding it is allowed, after the warning that names the item and the
    // item under it.
    await row.getByRole("cell", { name: title, exact: true }).click()
    await expect(page).toHaveURL(new RegExp(`/admin/pages/${String(id)}$`))
    await page.getByRole("switch", { name: "Közzétéve", exact: true }).click()
    await expect(
      page.getByText(
        `Ha elrejted az oldalt, a rá mutató menüpontok (1) az alájuk tartozókkal együtt eltűnnek a honlap Információk menüjéből, az Információk menü fáján pedig „Rejtett oldal” jelölést kapnak. Menüpontok: „${name}”`
      )
    ).toBeVisible()
    await expect(
      page.getByText(
        `Velük együtt eltűnnek az alájuk tartozó menüpontok is (1): „${childName}”`
      )
    ).toBeVisible()
    const saved = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === `/api/admin/pages/${id}` &&
        response.request().method() === "PUT"
    )
    await button(page, "Mentés és szerkesztés").press("Enter")
    expect((await saved).status()).toBe(200)
    await expect(
      page.getByText("A rejtett oldal nem látszik a honlapon.", {
        exact: false,
      })
    ).toBeVisible()
  })
})
