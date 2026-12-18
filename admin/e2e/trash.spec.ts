/**
 * The global trash, „Lomtár”, in a real browser against backend3 (parity
 * NEW-05; ADR 0011 §6, §8), on the labels: one record and several restored
 * and deleted for good by an admin, a restore that the server does only in
 * part, and an editor who is offered no permanent delete.
 *
 * It needs the seed account, an admin, and trashes labels of its own
 * (`written-labels.ts`) through the API: the delete's screens are in
 * `label-trash.spec.ts`. The E2E database has no second account (ADR 0040),
 * so the editor's test takes the admin's rights out of the answer of
 * `/auth/me`, from which the admin UI decides what to offer. What the server
 * refuses is in `tests/requests/admin_trash.rs`.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { writtenLabelName } from "./written-labels.ts"

/**
 * The screen with its largest page, so that what other tests delete at the
 * same time does not push a test's rows off it.
 */
const TRASH = "/admin/trash?page=1&perPage=100&sort=deleted_at&order=DESC"

/**
 * Creates labels and moves each to the trash before the next, so the same
 * name can come twice.
 *
 * @param page - the signed-in page, whose `fetch` sends the session cookie
 *   and the admin's `Origin`.
 * @param names - the labels' names.
 */
async function trashLabels(page: Page, names: string[]): Promise<void> {
  const statuses = await page.evaluate(async (names) => {
    const found: number[] = []
    for (const name of names) {
      const created = await fetch("/api/admin/labels", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name, color: "#8E24AA" }),
      })
      const { id } = await created.json()
      const deleted = await fetch(`/api/admin/labels/${id}`, {
        method: "DELETE",
      })
      found.push(created.status, deleted.status)
    }
    return found
  }, names)
  expect(statuses).toEqual(names.flatMap(() => [201, 200]))
}

/**
 * Moves live labels to the trash, at a test's end.
 *
 * @param page - the signed-in page.
 * @param names - the labels' names.
 */
async function removeLabels(page: Page, names: string[]): Promise<void> {
  const statuses = await page.evaluate(async (names) => {
    const found: number[] = []
    for (const name of names) {
      const query = new URLSearchParams({ q: name })
      const listed = await fetch(`/api/admin/labels?${query}`)
      const { data } = await listed.json()
      const deleted = await fetch(`/api/admin/labels/${data[0]?.id}`, {
        method: "DELETE",
      })
      found.push(deleted.status)
    }
    return found
  }, names)
  expect(statuses).toEqual(names.map(() => 200))
}

/**
 * A unique name for a label of these tests.
 *
 * @param rest - what tells it from the test's other labels.
 * @returns the name.
 */
const uniqueName = (rest: string) =>
  writtenLabelName(`${randomUUID().slice(0, 8)} ${rest}`)

/**
 * The rows of the labels with a name.
 *
 * @param page - the test's page.
 * @param name - the name.
 * @returns the rows.
 */
const rowsOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/** The toolbar of the selected rows. */
const toolbar = (page: Page) =>
  page.locator('[data-slot="card"]').filter({ hasText: "elem kijelölve" })

test("an admin restores and deletes for good, one record and several", async ({
  page,
}) => {
  await signIn(page)
  const single = uniqueName("egyedül")
  const twice = uniqueName("kétszer")
  const gone = uniqueName("végleg")
  await trashLabels(page, [single, twice, twice, gone])
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name: "Lomtár", exact: true })
    .click()
  await expect(page.getByRole("heading", { name: "Lomtár" })).toBeVisible()
  await page.goto(TRASH)

  // One record.
  const row = rowsOf(page, single)
  await expect(row).toContainText("Címke")
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await expect(row).toContainText(/\d{4}\. \d{2}\. \d{2}\. \d{2}:\d{2}/)
  await row.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${single}”.`)).toBeVisible()
  await expect(row).toHaveCount(0)

  // Two with one name: the second is refused, and only that one.
  const same = rowsOf(page, twice)
  await expect(same).toHaveCount(2)
  for (const index of [0, 1]) {
    await same.nth(index).getByRole("checkbox").click()
  }
  await expect(toolbar(page)).toContainText("2 elem kijelölve")
  await toolbar(page).getByRole("button", { name: "Visszaállítás" }).click()
  await expect(page.getByText(`Visszaállítva: „${twice}”.`)).toBeVisible()
  const refused = page
    .locator("[data-sonner-toast]")
    .filter({ hasText: "Nem sikerült visszaállítani:" })
  await expect(refused.getByRole("listitem")).toHaveText([
    `Címke: ${twice} – A címke nem állítható vissza, mert már van „${twice}” nevű címke (a kis- és nagybetűk nem számítanak). Előbb azt nevezd át vagy töröld!`,
  ])
  await refused.getByRole("button", { name: "Bezárás" }).click()
  await expect(refused).toHaveCount(0)
  await expect(same).toHaveCount(1)

  // The refused one is still selected, and goes for good with another.
  await rowsOf(page, gone).getByRole("checkbox").click()
  await expect(toolbar(page)).toContainText("2 elem kijelölve")
  await toolbar(page).getByRole("button", { name: "Végleges törlés" }).click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", {
      name: "Végleg törlöd a kijelölt elemeket (2)?",
    })
  ).toBeVisible()
  await expect(dialog.getByRole("listitem")).toHaveText([
    `Címke: ${gone}`,
    `Címke: ${twice}`,
  ])
  await dialog.getByRole("button", { name: "Végleges törlés" }).click()
  await expect(page.getByText("2 elem véglegesen törölve.")).toBeVisible()
  await expect(same).toHaveCount(0)
  await expect(rowsOf(page, gone)).toHaveCount(0)
  await expect(toolbar(page)).toHaveCount(0)

  await removeLabels(page, [single, twice])
})

test("an editor with `view logs` restores, and is offered no permanent delete", async ({
  page,
}) => {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const without = (actions: string[]) =>
      actions.filter((action) => action !== "purge")
    expect(me.access.trash).toContain("purge")
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: ["writer"],
        is_admin: false,
        access: {
          ...me.access,
          trash: without(me.access.trash),
          labels: without(me.access.labels),
        },
      },
    })
  })
  await signIn(page)
  const name = uniqueName("szerkesztő")
  await trashLabels(page, [name])
  await page.goto(TRASH)
  const row = rowsOf(page, name)
  await expect(row.getByRole("button")).toHaveText(["Visszaállítás"])
  await row.getByRole("checkbox").click()
  const restore = toolbar(page).getByRole("button", { name: "Visszaállítás" })
  await expect(restore).toBeVisible()
  await expect(
    toolbar(page).getByRole("button", { name: "Végleges törlés" })
  ).toHaveCount(0)
  await restore.click()
  await expect(row).toHaveCount(0)
  await removeLabels(page, [name])
})
