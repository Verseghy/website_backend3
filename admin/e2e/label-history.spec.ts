/**
 * The history panel, „Előzmények”, in a real browser against backend3
 * (parity NEW-06, NEW-07; ADR 0011 §8), on a label: each save of the edit
 * page adds a revision and an activity entry, and any two revisions can be
 * compared.
 *
 * It needs the seed account, and writes a label of its own
 * (`written-labels.ts`).
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { deleteOpenLabel, writtenLabelName } from "./written-labels.ts"

/** A time as ADR 0021 §5 writes it. */
const TIME = /^\d{4}\. \d{2}\. \d{2}\. \d{2}:\d{2}$/

/**
 * The rows of a table of the panel, without its header.
 *
 * @param page - the test's page.
 * @param name - the table's name.
 * @returns the rows.
 */
const rows = (page: Page, name: string) =>
  page.getByRole("table", { name, exact: true }).locator("tbody tr")

test("the history of a label lists its revisions and compares any two", async ({
  page,
}) => {
  const unique = randomUUID().slice(0, 8)
  const names = [1, 2, 3].map((number) =>
    writtenLabelName(`${unique} előzmény ${number}`)
  )
  const name = page.getByRole("textbox", { name: /^Név/ })
  const save = page.getByRole("button", { name: "Mentés és szerkesztés" })

  await signIn(page)
  await page.goto("/admin/labels/create")
  await name.fill(names[0])
  await page.locator('input[name="color"]').fill("#43A047")
  await save.click()
  await expect(page).toHaveURL(/\/admin\/labels\/\d+$/)

  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  const revisions = rows(page, "Változatok")
  await expect(revisions).toHaveCount(1)
  await expect(page.getByText("Még csak egy változat van")).toBeVisible()

  // The open panel follows each save that stays on the page.
  for (const [index, next] of names.slice(1).entries()) {
    await name.fill(next)
    await save.click()
    await expect(revisions).toHaveCount(index + 2)
  }
  const newest = revisions.first().getByRole("cell")
  await expect(newest.nth(2)).toHaveText("3. változat")
  await expect(newest.nth(3)).toHaveText(TIME)
  await expect(newest.nth(4)).toHaveText(SEED_ACCOUNT.name)
  await expect(newest.nth(5)).toHaveText("Módosítás")
  await expect(revisions.last()).toContainText("Létrehozás")

  const nameRow = rows(page, "Összehasonlítás").first()
  await expect(nameRow).toContainText("módosult")
  await expect(nameRow.getByRole("cell")).toHaveText([names[1], names[2]])
  await page.getByRole("radio", { name: "Előtte: 1. változat" }).check()
  await expect(nameRow.getByRole("cell")).toHaveText([names[0], names[2]])
  await page.getByRole("radio", { name: "Utána: 2. változat" }).check()
  await expect(nameRow.getByRole("cell")).toHaveText([names[0], names[1]])

  const entries = rows(page, "Tevékenységnapló")
  await expect(entries).toHaveCount(3)
  await expect(entries.first()).toContainText("MódosításNév3. változat")

  await deleteOpenLabel(page)
})
