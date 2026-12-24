/**
 * The trash in a real browser against backend3 (parity NEW-05, LBL-01,
 * SHR-12; ADR 0011 §3, §6, §8), on the labels: a label deleted from its edit
 * page and from the list, brought back with „Visszavonás” and from the
 * „Lomtár” filter, and deleted for good, which only an admin is offered; and
 * several labels deleted from the list at once (ADR 0056).
 *
 * It needs the seed account, an admin, and writes labels of its own
 * (`written-labels.ts`). The E2E database has no second account (ADR 0040),
 * so the editor's test takes the admin's rights out of the answer of
 * `/auth/me`, from which the admin UI decides what to offer. What the server
 * refuses an editor is in `tests/requests/admin_labels_trash.rs`.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, expectEditPage, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { noticeWith } from "./sonner-notices.ts"
import {
  deleteOpenLabel,
  expectLabelUsageShown,
  writtenLabelName,
} from "./written-labels.ts"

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
  await expectEditPage(page, /\/admin\/labels\/\d+$/)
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
 * Deletes a label with its row's „Törlés” and the question's, once
 * the question shows the label's usage (`expectLabelUsageShown`).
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
  await expectLabelUsageShown(dialog)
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

/**
 * Makes the admin UI take the seed account for a writer.
 *
 * @param page - the test's page, before the sign-in.
 */
async function playEditor(page: Page): Promise<void> {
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
        // A writer has no `view logs`, so no global trash either.
        access: { ...me.access, labels, trash: [] },
      },
    })
  })
}

test("an editor deletes, undoes and restores, and is offered no permanent delete", async ({
  page,
}) => {
  await playEditor(page)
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

/** The toolbar of the selected rows. */
const toolbar = (page: Page) =>
  page.locator('[data-slot="card"]').filter({ hasText: "elem kijelölve" })

/**
 * Creates labels through the API and opens the list of exactly those, all
 * selected.
 *
 * @param page - the signed-in page, whose `fetch` sends the session cookie
 *   and the admin's `Origin`.
 * @param endings - what tells the labels' names apart.
 * @returns the labels' ids and names, in the order of `endings`.
 */
async function selectNewLabels(page: Page, endings: string[]) {
  const start = writtenLabelName(randomUUID().slice(0, 8))
  const names = endings.map((ending) => `${start} ${ending}`)
  const ids = await page.evaluate(async (names) => {
    const created: number[] = []
    for (const name of names) {
      const response = await fetch("/api/admin/labels", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name, color: "#8E24AA" }),
      })
      created.push((await response.json()).id)
    }
    return created
  }, names)
  await openList(page, start)
  for (const name of names) {
    await expect(rowOf(page, name)).toBeVisible()
  }
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  await expect(toolbar(page)).toContainText(`${names.length} elem kijelölve`)
  return names.map((name, index) => ({ id: ids[index], name }))
}

/**
 * Deletes the selected labels, after the question with their number.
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
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog).toHaveCount(0)
}

test("an admin deletes several labels at once, and hears which one was refused", async ({
  page,
}) => {
  await signIn(page)
  const [first, elsewhere, last] = await selectNewLabels(page, [
    "alma",
    "máshol",
    "zene",
  ])
  // Another editor deletes one while it is selected here.
  const status = await page.evaluate(
    async (id) =>
      (await fetch(`/api/admin/labels/${id}`, { method: "DELETE" })).status,
    elsewhere.id
  )
  expect(status).toBe(200)

  await deleteSelected(page, 3)
  const notice = noticeWith(page, "2 elem a lomtárba került.")
  await expect(notice.getByRole("listitem")).toHaveText([
    new RegExp(`^Címke: ${elsewhere.name} – `),
  ])
  for (const { name } of [first, elsewhere, last]) {
    await expect(rowOf(page, name)).toHaveCount(0)
  }
  await expect(toolbar(page)).toHaveCount(0)

  // Back come exactly the two that this delete moved.
  await notice.getByRole("button", { name: "Visszavonás" }).click()
  await expect(page.getByText("2 elem visszaállítva.")).toBeVisible()
  await expect(rowOf(page, first.name)).toBeVisible()
  await expect(rowOf(page, last.name)).toBeVisible()
  await expect(rowOf(page, elsewhere.name)).toHaveCount(0)

  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  await deleteSelected(page, 2)
  await expect(rowOf(page, first.name)).toHaveCount(0)
})

test("an editor deletes several labels and undoes it, and selects none in the trash", async ({
  page,
}) => {
  await playEditor(page)
  await signIn(page)
  const labels = await selectNewLabels(page, ["alma", "zene"])

  // Another order empties the selection.
  await button(page, "Név").click()
  await expect(toolbar(page)).toHaveCount(0)
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  await deleteSelected(page, 2)
  await button(page, "Visszavonás").click()
  await expect(page.getByText("2 elem visszaállítva.")).toBeVisible()
  for (const { name } of labels) {
    await expect(rowOf(page, name)).toBeVisible()
  }

  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  await deleteSelected(page, 2)
  await button(page, "Lomtár").click()
  for (const { name } of labels) {
    await expect(rowOf(page, name)).toBeVisible()
  }
  await expect(page.getByRole("checkbox")).toHaveCount(0)
})
