/**
 * The history panel, „Előzmények”, in a real browser against backend3
 * (parity NEW-06, NEW-07; ADR 0011 §8), on a label: each save of the edit
 * page adds a revision and an activity entry, any two revisions can be
 * compared, also in a narrow window, where the comparison stays in place
 * while a newly picked revision loads and its table scrolls in its own box,
 * and an earlier one can be loaded into the form and saved.
 *
 * The tests need the seed account, and each writes a label of its own
 * (`written-labels.ts`).
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, expectEditPage, signIn, test } from "./fixtures.ts"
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

/**
 * Creates a label and opens the history on its edit page.
 *
 * @param page - the test's page, not signed in yet.
 * @returns three names for it, the first of which it has, and what saves it
 *   and stays on the page.
 */
async function openHistory(page: Page) {
  const unique = randomUUID().slice(0, 8)
  const names = [1, 2, 3].map((number) =>
    writtenLabelName(`${unique} előzmény ${number}`)
  )
  const name = page.getByRole("textbox", { name: /^Név/ })
  const color = page.locator('input[name="color"]')
  const save = page.getByRole("button", { name: "Mentés és szerkesztés" })

  await signIn(page)
  await page.goto("/admin/labels/create")
  await name.fill(names[0])
  await color.fill("#43A047")
  await save.click()
  await expectEditPage(page, /\/admin\/labels\/\d+$/)
  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  return { names, name, color, save }
}

test("the history of a label lists its revisions and compares any two", async ({
  page,
}) => {
  const { names, name, save } = await openHistory(page)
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

  // In a narrow window the comparison stays in place while a newly picked
  // revision loads, and its table scrolls in a box of its own, so nothing of
  // the page scrolls sideways. The page is opened again, so that it holds
  // only the newest pair: it had read revision 1 already, for the first
  // comparison, and a revision is read once.
  await page.setViewportSize({ width: 420, height: 900 })
  await page.reload()
  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  await expect(nameRow.getByRole("cell")).toHaveText([names[1], names[2]])
  let release = () => {}
  const held = new Promise<void>((resolve) => {
    release = resolve
  })
  const firstRevision = /\/api\/admin\/labels\/\d+\/revisions\/1$/
  await page.route(firstRevision, async (route) => {
    await held
    await route.continue()
  })
  const asked = page.waitForRequest(firstRevision)
  await page.getByRole("radio", { name: "Előtte: 1. változat" }).check()
  // From here on the panel waits for revision 1.
  await asked
  const comparison = page.getByRole("table", {
    name: "Összehasonlítás",
    exact: true,
  })
  await expect(
    comparison.getByRole("columnheader", { name: "Előtte: 2. változat" })
  ).toBeVisible()
  await expect(nameRow.getByRole("cell")).toHaveText([names[1], names[2]])
  expect(
    await page.evaluate(
      () =>
        document.documentElement.scrollWidth -
        document.documentElement.clientWidth
    )
  ).toBe(0)
  expect(
    await comparison
      .locator("..")
      .evaluate((box) => [
        getComputedStyle(box).overflowX,
        box.clientWidth <= document.documentElement.clientWidth,
      ])
  ).toEqual(["auto", true])
  release()
  await expect(nameRow.getByRole("cell")).toHaveText([names[0], names[2]])
  await expect(
    comparison.getByRole("columnheader", { name: "Előtte: 1. változat" })
  ).toBeVisible()
  await page.setViewportSize({ width: 1280, height: 720 })
  await page.getByRole("radio", { name: "Utána: 2. változat" }).check()
  await expect(nameRow.getByRole("cell")).toHaveText([names[0], names[1]])

  const entries = rows(page, "Tevékenységnapló")
  await expect(entries).toHaveCount(3)
  await expect(entries.first()).toContainText("MódosításNév3. változat")

  await deleteOpenLabel(page)
})

test("an earlier revision is loaded into the form, and only a save restores it", async ({
  page,
}) => {
  const { names, name, color, save } = await openHistory(page)
  const revisions = rows(page, "Változatok")
  await expect(revisions).toHaveCount(1)
  await name.fill(names[1])
  await color.fill("#E53935")
  await save.click()
  await expect(revisions).toHaveCount(2)

  await page
    .getByRole("button", {
      name: "Visszaállítás erre a változatra: 1. változat",
    })
    .click()
  const notice = page
    .getByRole("status")
    .filter({ hasText: "Betöltve az űrlapba: 1. változat." })
  await expect(notice).toBeFocused()
  await expect(notice).toBeInViewport()
  await expect(name).toHaveValue(names[0])
  await expect(color).toHaveValue("#43A047")

  // Nothing is stored yet: the page, read again, still has the second name.
  await page.reload()
  await expect(name).toHaveValue(names[1])
  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  await expect(revisions).toHaveCount(2)

  await page
    .getByRole("button", {
      name: "Visszaállítás erre a változatra: 1. változat",
    })
    .click()
  await expect(name).toHaveValue(names[0])
  await save.click()
  await expect(revisions).toHaveCount(3)
  await expect(revisions.first()).toContainText(
    "Visszaállítás egy korábbi változatra"
  )
  await expect(notice).toHaveCount(0)
  await expect(rows(page, "Tevékenységnapló").first()).toContainText(
    "Visszaállítás egy korábbi változatraSzín, Név3. változat"
  )

  // In a narrow window the rows wrap, so no column is cut off.
  await page.setViewportSize({ width: 420, height: 900 })
  for (const title of ["Változatok", "Tevékenységnapló"]) {
    await expect
      .poll(() =>
        page
          .getByRole("table", { name: title, exact: true })
          .locator("..")
          .evaluate((box) => box.scrollWidth - box.clientWidth)
      )
      .toBe(0)
  }

  await page.reload()
  await expect(name).toHaveValue(names[0])
  await expect(color).toHaveValue("#43A047")

  await deleteOpenLabel(page)
})
