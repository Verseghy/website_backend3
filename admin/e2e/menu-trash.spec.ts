/**
 * The trash of the „Információk menü” in a real browser against backend3
 * (parity MENU-01, NEW-05; ADR 0011 §3, §6, §8, ADR 0018 §3.3): an item
 * deleted from its form beside the tree, which closes its gap, brought back
 * with „Visszavonás” and from the menu's own trash, „Lomtár” in the tree's
 * header, each time last in its menücsoport, and deleted for good there by
 * an admin; a menücsoport whose delete is refused by the names of its items,
 * and an item whose restore is refused while its menücsoport is in the
 * trash, by the menücsoport's name, which comes back first; and a deleted
 * item in the global trash, under its type, brought back from there. What
 * every resource's trash shares is tested with the labels
 * (`label-trash.spec.ts`, `trash.spec.ts`), and what the server refuses an
 * account without `edit menu` or without the `admin` role in
 * `tests/requests/admin_menu_items_trash.rs`.
 *
 * It needs the seed account, an admin, and writes menu items of its own
 * through the API, which it deletes for good after each test
 * (`written-menu-items.ts`). Every name ends in random characters, so the
 * tests that run beside it find only their own items in the one tree and
 * the one trash that they share; an item that the test deleted is the
 * newest one there, so it is on the trash's first page.
 */
import { randomUUID } from "node:crypto"

import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { closeShownNotice, notices } from "./sonner-notices.ts"
import { purgeMenuItems } from "./written-menu-items.ts"

/** The menu items' endpoint. */
const MENU_ITEMS_PATH = "/api/admin/menu-items"

/** The admin's path of the menu's tree. */
const TREE = "/admin/menu_items"

/** The ids of the items that the running test has created. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgeMenuItems(page, ids)
})

/**
 * A unique name for a written item.
 *
 * @param what - the start of the name.
 * @returns the name, which ends in eight random characters.
 */
function writtenName(what: string): string {
  return `${what} ${randomUUID().slice(0, 8)}`
}

/**
 * Creates an internal link through the API, and joins it to
 * {@link written}.
 *
 * @param page - the signed-in page, on an admin address.
 * @param name - the item's name.
 * @param parentId - its menücsoport's id, or `null` for the top level.
 * @returns the item's id.
 */
async function createItem(
  page: Page,
  name: string,
  parentId: number | null
): Promise<number> {
  const response = await page.request.post(MENU_ITEMS_PATH, {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: {
      name,
      kind: "internal_link",
      page_id: null,
      link: "/rolunk",
      parent_id: parentId,
    },
  })
  expect(response.status(), `create ${name}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.push(id)
  return id
}

/**
 * Moves an item to the trash through the API, for a test about something
 * else than the delete.
 *
 * @param page - the signed-in page, on an admin address.
 * @param id - the item's id.
 */
async function deleteItem(page: Page, id: number): Promise<void> {
  const response = await page.request.delete(
    `${MENU_ITEMS_PATH}/${String(id)}`,
    { headers: { Origin: new URL(page.url()).origin } }
  )
  expect(response.status(), `delete ${String(id)}`).toBe(200)
}

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/**
 * The link of that exact name in the page's content, not in the sidebar,
 * which has a „Lomtár” of its own, the global trash.
 *
 * @param page - the test's page.
 * @param name - the link's text.
 * @returns its locator.
 */
const contentLink = (page: Page, name: string) =>
  page.getByRole("main").getByRole("link", { name, exact: true })

/**
 * The tree's landmark.
 *
 * @param page - the test's page.
 * @returns its locator.
 */
function treeOf(page: Page): Locator {
  return page.getByRole("navigation", { name: "Menüpontok", exact: true })
}

/**
 * The links of a menücsoport's items in the tree, in the menu's order.
 *
 * Found from the menücsoport's button, not by the id of the list that the
 * button names: React numbers that id in the order in which the parts of the
 * page appear, and `openForm` loads the page, after which the tree may come
 * before the form or after it. This locator holds across loads.
 *
 * @param page - the test's page, on the tree.
 * @param group - the menücsoport's name.
 * @returns the links' locator.
 */
function itemsOf(page: Page, group: string): Locator {
  const toggle = page.getByRole("button", {
    name: `„${group}” alatti elemek megjelenítése vagy elrejtése`,
    exact: true,
  })
  return treeOf(page)
    .getByRole("listitem")
    .filter({ has: toggle })
    .getByRole("list")
    .getByRole("link")
}

/**
 * An item's row of the trash on screen.
 *
 * @param page - the test's page.
 * @param name - the item's name.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/**
 * Opens an item's form beside the tree and waits until it has read the
 * item.
 *
 * @param page - the test's page.
 * @param id - the item's id.
 * @param name - its name.
 */
async function openForm(page: Page, id: number, name: string): Promise<void> {
  await page.goto(`${TREE}/${String(id)}`)
  await expect(
    page.getByRole("heading", { name: `Menüpont szerkesztése: ${name}` })
  ).toBeVisible()
}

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
 * Opens the menu's trash with the link in the tree's header.
 *
 * @param page - the test's page, on the tree.
 */
async function openTrash(page: Page): Promise<void> {
  await contentLink(page, "Lomtár").click()
  await expect(page).toHaveURL(new RegExp(`${TREE}/trash$`))
  await expect(
    page.getByRole("region", { name: "Lomtár", exact: true })
  ).toBeVisible()
}

test("an item deleted from its form comes back with „Visszavonás” and from the menu's trash, last each time, and goes for good", async ({
  page,
}) => {
  // Three deletes, an undo, two visits to the trash and a purge: with the
  // browser slowed four times on a busy machine that took from 69 to over 90
  // seconds, so it gets three times the default.
  test.slow()
  await signIn(page)
  await page.goto(TREE)
  const group = writtenName("E2E lomtár")
  const [first, second, third] = ["első", "második", "harmadik"].map(
    (what) => `${group} ${what}`
  )
  const groupId = await createItem(page, group, null)
  const ids = new Map<string, number>()
  for (const name of [first, second, third]) {
    ids.set(name, await createItem(page, name, groupId))
  }

  // From the form beside the tree, which goes back to the tree alone; the
  // others close the gap.
  await openForm(page, Number(ids.get(first)), first)
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${first}”.`)).toBeVisible()
  await expect(page).toHaveURL(new RegExp(`${TREE}$`))
  const items = itemsOf(page, group)
  await expect(items).toHaveText([second, third])
  // Back with the notice's „Visszavonás”: last in its menücsoport.
  await button(page, "Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${first}”.`)).toBeVisible()
  await expect(items).toHaveText([second, third, first])

  // Again, and back from the menu's trash, which names its menücsoport and
  // who deleted it.
  await openForm(page, Number(ids.get(second)), second)
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page).toHaveURL(new RegExp(`${TREE}$`))
  await expect(items).toHaveText([third, first])
  await openTrash(page)
  const row = rowOf(page, second)
  await expect(row).toContainText(group)
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await expect(treeOf(page)).toHaveCount(0)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${second}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)
  await contentLink(page, "Vissza az Információk menühöz").click()
  await expect(page).toHaveURL(new RegExp(`${TREE}$`))
  await expect(itemsOf(page, group)).toHaveText([third, first, second])

  // For good, from the menu's trash.
  await openForm(page, Number(ids.get(third)), third)
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page).toHaveURL(new RegExp(`${TREE}$`))
  await openTrash(page)
  const thirdRow = rowOf(page, third)
  await thirdRow.getByRole("button", { name: "Végleges törlés" }).click()
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Végleges törlés" })
    .click()
  await expect(page.getByText(`Véglegesen törölve: „${third}”.`)).toBeVisible()
  await expect(thirdRow).toHaveCount(0)
  await contentLink(page, "Vissza az Információk menühöz").click()
  await expect(itemsOf(page, group)).toHaveText([first, second])
})

test("the global trash lists a deleted item under its type and brings it back", async ({
  page,
}) => {
  await signIn(page)
  await page.goto(TREE)
  const name = writtenName("E2E globális lomtár")
  const id = await createItem(page, name, null)
  await deleteItem(page, id)

  // The largest page, so that what other tests delete at the same time does
  // not push the row off it.
  await page.goto("/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC")
  const row = rowOf(page, name)
  await expect(row).toContainText("Menüpont")
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${name}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)

  await page.goto(TREE)
  await expect(
    treeOf(page).getByRole("link", { name, exact: true })
  ).toBeVisible()
})

test.describe("a refused step", () => {
  test.use({
    expectedHttpErrors: [
      [
        { status: 409, path: /^\/api\/admin\/menu-items\/\d+$/ },
        { status: 409, path: /^\/api\/admin\/menu-items\/\d+\/restore$/ },
      ],
      { scope: "test" },
    ],
  })

  test("a menücsoport with items is refused by their names, and an item whose menücsoport is in the trash by the menücsoport's name", async ({
    page,
  }) => {
    await signIn(page)
    await page.goto(TREE)
    const group = writtenName("E2E megtagadott")
    const item = `${group} menüpont`
    const groupId = await createItem(page, group, null)
    const itemId = await createItem(page, item, groupId)
    const notice = notices(page)

    // The menücsoport's delete, refused by its item's name (ADR 0018 §3.3).
    await openForm(page, groupId, group)
    await button(page, "Törlés").click()
    await confirmDelete(page)
    await expect(notice).toHaveText(
      `A menücsoport nem törölhető, amíg menüpontok vannak benne. Előbb helyezd át vagy töröld a benne lévő 1 menüpontot! Menüpontok: „${item}”`
    )
    await closeShownNotice(notice)
    await expect(
      treeOf(page).getByRole("link", { name: group, exact: true })
    ).toBeVisible()

    // The item first, then the menücsoport: the item's restore is refused
    // by the menücsoport's name while that is in the trash.
    await deleteItem(page, itemId)
    await deleteItem(page, groupId)
    await page.goto(`${TREE}/trash`)
    const itemRow = rowOf(page, item)
    await itemRow.getByRole("button", { name: "Visszaállítás" }).click()
    await expect(notice).toHaveText(
      `A menüpont nem állítható vissza, mert a menücsoportja, „${group}”, a lomtárban van. Előbb azt állítsd vissza!`
    )
    await closeShownNotice(notice)
    await expect(itemRow).toBeVisible()

    // The menücsoport first, then its item. The item's row names the
    // menücsoport too, in its own column; the menücsoport's is on the top
    // level.
    await rowOf(page, group)
      .filter({ hasText: "Felső szint" })
      .getByRole("button", { name: "Visszaállítás" })
      .click()
    await expect(page.getByText(`Visszaállítva: „${group}”.`)).toBeVisible()
    await itemRow.getByRole("button", { name: "Visszaállítás" }).click()
    await expect(page.getByText(`Visszaállítva: „${item}”.`)).toBeVisible()
    await contentLink(page, "Vissza az Információk menühöz").click()
    await expect(itemsOf(page, group)).toHaveText([item])
  })
})
