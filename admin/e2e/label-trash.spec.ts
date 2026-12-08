/**
 * The trash in a real browser against backend3 (parity NEW-05, LBL-01,
 * SHR-12; ADR 0011 §3, §6, §8), on the labels: a label deleted from its edit
 * page and from the list, brought back with „Visszavonás” and from the
 * „Lomtár” filter, and deleted for good, which only an admin is offered.
 *
 * It needs the seed account, an admin, and writes labels of its own
 * (`written-labels.ts`). The E2E database has no second account (ADR 0040),
 * so the editor's test takes the admin's rights out of the answer of
 * `/auth/me`, from which the admin UI decides what to offer. What the server
 * refuses an editor is in `tests/requests/admin_labels_trash.rs`.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { deleteOpenLabel, writtenLabelName } from "./written-labels.ts"

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/**
 * Creates a label, and stays on its edit page.
 *
 * @param page - the signed-in page.
 * @returns the label's unique name.
 */
async function createLabel(page: Page): Promise<string> {
  const name = writtenLabelName(`${randomUUID().slice(0, 8)} lomtár`)
  await page.goto("/admin/labels/create")
  await page.getByRole("textbox", { name: /^Név/ }).fill(name)
  await page.locator('input[name="color"]').fill("#8E24AA")
  await button(page, "Mentés és szerkesztés").click()
  await expect(page).toHaveURL(/\/admin\/labels\/\d+$/)
  return name
}

/**
 * A label's row of the list on screen.
 *
 * @param page - the test's page.
 * @param name - the label's name.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/**
 * Opens the list of the live labels, searched for one label.
 *
 * @param page - the test's page.
 * @param name - the label's name.
 * @returns the label's row.
 */
async function openList(page: Page, name: string) {
  const filter = encodeURIComponent(JSON.stringify({ q: name }))
  await page.goto(`/admin/labels?filter=${filter}`)
  return rowOf(page, name)
}

/**
 * Deletes a label with its row's „Törlés” and the question's.
 *
 * @param page - the test's page, on the list.
 * @param name - the label's name.
 */
async function deleteFromList(page: Page, name: string): Promise<void> {
  await rowOf(page, name)
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", { name: `Törlöd ezt: „${name}”?` })
  ).toBeVisible()
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(rowOf(page, name)).toHaveCount(0)
}

test("an admin deletes a label, undoes it, restores it from the trash and deletes it for good", async ({
  page,
}) => {
  await signIn(page)
  const name = await createLabel(page)

  // From the edit page, and back with the notice's „Visszavonás”.
  await deleteOpenLabel(page)
  await button(page, "Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${name}”.`)).toBeVisible()
  await expect(await openList(page, name)).toBeVisible()

  // From the list, and back from the trash.
  await deleteFromList(page, name)
  await button(page, "Lomtár").click()
  const trashed = rowOf(page, name)
  await expect(trashed).toContainText(SEED_ACCOUNT.name)
  await expect(trashed).toContainText(/\d{4}\. \d{2}\. \d{2}\. \d{2}:\d{2}/)
  await trashed.getByRole("button", { name: "Visszaállítás" }).click()
  await expect(trashed).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(rowOf(page, name)).toBeVisible()

  // For good.
  await deleteFromList(page, name)
  await button(page, "Lomtár").click()
  await trashed.getByRole("button", { name: "Végleges törlés" }).click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", { name: `Végleg törlöd ezt: „${name}”?` })
  ).toBeVisible()
  await dialog.getByRole("button", { name: "Végleges törlés" }).click()
  await expect(page.getByText(`Véglegesen törölve: „${name}”.`)).toBeVisible()
  await expect(trashed).toHaveCount(0)
})

test("an editor deletes, undoes and restores, and is offered no permanent delete", async ({
  page,
}) => {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    const labels = (me.access.labels as string[]).filter(
      (action) => action !== "purge"
    )
    expect(labels).toContain("restore")
    await route.fulfill({
      response,
      json: {
        ...me,
        roles: ["writer"],
        is_admin: false,
        access: { ...me.access, labels },
      },
    })
  })
  await signIn(page)
  const name = await createLabel(page)
  await expect(await openList(page, name)).toBeVisible()

  await deleteFromList(page, name)
  await button(page, "Visszavonás").click()
  await expect(rowOf(page, name)).toBeVisible()

  await deleteFromList(page, name)
  await button(page, "Lomtár").click()
  const row = rowOf(page, name)
  const restore = row.getByRole("button", { name: "Visszaállítás" })
  await expect(restore).toBeVisible()
  await expect(row.getByRole("button")).toHaveCount(1)
  await restore.click()
  await expect(row).toHaveCount(0)

  await button(page, "Lomtár").click()
  await deleteFromList(page, name)
})
