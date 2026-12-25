/**
 * A whole week entered into „Heti étlap” from the keyboard alone, in a real
 * browser against backend3 (ADR 0018 §4.2, "Keyboard" and "Slots"; parity
 * NEW-11): from the week picker, Tab moves through the slots row by row; a
 * name typed on a slot opens its search, and Enter picks the highlighted
 * dish and leaves the focus on the slot; the course filter of a slot, soup,
 * main dish and dessert by default, is switched one Tab after the search box,
 * for a day with two main dishes; Backspace takes a wrong dish off; a row
 * that Tab only passes means no menu; and „Mentés” follows the last slot. The
 * page reads the saved week again after a reload. No test here uses the
 * pointer; the pure rules of the keys are `slot-keys.test.ts`'s.
 *
 * What only a browser shows:
 *
 * - The popup takes the focus a frame after it opens, so the first characters
 *   of a name typed without a pause, spaces included, reach the slot's button
 *   and the rest the search box, and none may be lost. The tests type each
 *   name as fast as Playwright sends keys.
 * - The popup fades out after Enter and Escape, and the keys pressed
 *   meanwhile must reach the slot, not the closing popup. The second test
 *   therefore presses Tab right after them, with no wait between the two,
 *   which the first one's steps (`enterDish`) would hide.
 *
 * It needs the seed account: `LOCO_ENV=e2e cargo loco db seed` after the
 * server has migrated `backend3_e2e`. Each test writes its own dishes, with
 * random names, and the first one the days of a random week of 2028 or 2029,
 * which no other test writes and the seed leaves empty; each deletes what it
 * wrote for good when it ends (`week-editor.ts`).
 */
import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { closeNotice } from "./sonner-notices.ts"
import {
  awaitHighlighted,
  createDish,
  openFreeWeek,
  pickHighlighted,
  purgeWrittenWeek,
  rowSlots,
  saveWeek,
  slotButton,
  slotDish,
  slotSearch,
  type SlotIndex,
  type WrittenDish,
  type WrittenWeek,
} from "./week-editor.ts"

/** The records that the running test has created. */
let written: WrittenWeek = { canteen_days: [], dishes: [] }

test.afterEach(async ({ page }) => {
  const last = written
  written = { canteen_days: [], dishes: [] }
  await purgeWrittenWeek(page, last)
})

/**
 * Types a dish's name on the focused slot and picks the dish with Enter,
 * after which the slot shows it and has the focus again.
 *
 * @param page - the test's page.
 * @param row - the row's group.
 * @param slot - the slot's index.
 * @param name - the dish's name.
 */
async function enterDish(
  page: Page,
  row: Locator,
  slot: SlotIndex,
  name: string
) {
  await expect(slotButton(row, slot)).toBeFocused()
  await page.keyboard.type(name)
  await pickHighlighted(slotSearch(page, slot), name)
  await expect(slotDish(row, slot)).toHaveText(name)
  await expect(slotButton(row, slot)).toBeFocused()
}

test("enters a whole week by keyboard, saves it and shows it after a reload", async ({
  page,
}) => {
  // Twelve dishes, each with two answers of the server to wait for and the list
  // drawn anew at every letter: with the browser slowed four times on a busy
  // machine that took from 72 to over 90 seconds, so it gets three times that.
  test.slow()
  await signIn(page)
  const soup = await createDish(page, "soup", written)
  const otherSoup = await createDish(page, "soup", written)
  const main = await createDish(page, "main_dish", written)
  const otherMain = await createDish(page, "main_dish", written)
  const dessert = await createDish(page, "dessert", written)
  const { path, shown } = await openFreeWeek(page, 2028, 2029)
  const rows = shown.map((date) => rowSlots(page, date))
  const [, tuesday, wednesday, thursday] = rows as [
    Locator,
    Locator,
    Locator,
    Locator,
    Locator,
  ]
  /** The week: Wednesday is a holiday, and Thursday has no dessert. */
  const menu: readonly (readonly (WrittenDish | null)[])[] = [
    [soup, main, dessert],
    [otherSoup, main, otherMain],
    [null, null, null],
    [soup, otherMain, null],
    [otherSoup, main, dessert],
  ]
  // Every slot starts with the filter of its own course.
  for (const [slot, course] of (
    ["Leves", "Főétel", "Desszert"] as const
  ).entries()) {
    await expect(
      slotButton(wednesday, slot as SlotIndex)
    ).toHaveAccessibleDescription(`Fogás: ${course}`)
  }

  // The grid follows the week picker.
  await page.getByRole("link", { name: "Következő hét" }).focus()
  await page.keyboard.press("Tab")
  for (const [index, row] of rows.entries()) {
    for (const [at, dish] of (menu[index] ?? []).entries()) {
      const slot = at as SlotIndex
      await expect(slotButton(row, slot)).toBeFocused()
      if (dish === otherMain && slot === 2) {
        // Tuesday's second main dish: open the slot, switch its course.
        await page.keyboard.press("Enter")
        const popup = slotSearch(page, slot)
        await expect(popup.getByRole("combobox")).toBeFocused()
        await page.keyboard.press("Tab")
        await expect(
          popup.getByRole("radio", { name: "Desszert" })
        ).toBeFocused()
        await page.keyboard.press("ArrowUp")
        await expect(popup.getByRole("radio", { name: "Főétel" })).toBeChecked()
        await expect(slotButton(tuesday, slot)).toHaveAccessibleDescription(
          "Fogás: Főétel"
        )
        await page.keyboard.press("Shift+Tab")
        await expect(popup.getByRole("combobox")).toBeFocused()
        await page.keyboard.type(dish.name)
        await pickHighlighted(popup, dish.name)
        await expect(slotDish(row, slot)).toHaveText(dish.name)
        await expect(slotButton(row, slot)).toBeFocused()
      } else if (dish !== null) {
        if (row === thursday && slot === 1) {
          // A wrong dish first, which Backspace takes off.
          await enterDish(page, row, slot, main.name)
          await page.keyboard.press("Backspace")
          await expect(slotDish(row, slot)).toHaveCount(0)
        }
        await enterDish(page, row, slot, dish.name)
      }
      await page.keyboard.press("Tab")
    }
  }
  await expect(
    page.getByRole("button", { name: "Mentés", exact: true })
  ).toBeFocused()
  const saved = await saveWeek(
    page,
    () => page.keyboard.press("Enter"),
    path,
    written
  )
  expect(saved.weekdays.map(({ day }) => day?.dish_ids ?? null)).toEqual(
    menu.map((dishes) => {
      const ids = dishes.flatMap((dish) => (dish === null ? [] : [dish.id]))
      return ids.length === 0 ? null : ids
    })
  )
  await closeNotice(page, "A heti étlap mentve.")

  await page.reload()
  for (const [index, row] of rows.entries()) {
    for (const [at, dish] of (menu[index] ?? []).entries()) {
      const slot = at as SlotIndex
      await expect(slotButton(row, slot)).toBeVisible()
      if (dish === null) {
        await expect(slotDish(row, slot)).toHaveCount(0)
      } else {
        await expect(slotDish(row, slot)).toHaveText(dish.name)
      }
    }
  }
  // The holiday has no day, and Tuesday's third slot its main dish's course.
  await expect(
    page.getByRole("link", { name: / étlapjának szerkesztése$/ })
  ).toHaveCount(4)
  await expect(slotButton(tuesday, 2)).toHaveAccessibleDescription(
    "Fogás: Főétel"
  )
})

test("goes on from the slot at once after Enter and Escape, while the popup still fades out, and a held Enter picks one dish", async ({
  page,
}) => {
  await signIn(page)
  const soup = await createDish(page, "soup", written)
  const main = await createDish(page, "main_dish", written)
  const { shown } = await openFreeWeek(page, 2028, 2029)
  const monday = rowSlots(page, shown[0] ?? "")
  await slotButton(monday, 0).focus()

  // Tab right after Enter, with no wait between them: it leaves the slot, and
  // the next name goes to the next slot.
  await page.keyboard.type(soup.name)
  await awaitHighlighted(slotSearch(page, 0), soup.name)
  await page.keyboard.press("Enter")
  await page.keyboard.press("Tab")
  await page.keyboard.type(main.name)
  await awaitHighlighted(slotSearch(page, 1), main.name)
  await expect(slotDish(monday, 0)).toHaveText(soup.name)
  await page.keyboard.press("Enter")
  await page.keyboard.press("Tab")
  await expect(slotButton(monday, 2)).toBeFocused()
  await expect(slotDish(monday, 1)).toHaveText(main.name)

  // The same after Escape, which picks nothing.
  await page.keyboard.type(soup.name)
  await awaitHighlighted(slotSearch(page, 2), soup.name)
  await page.keyboard.press("Escape")
  await page.keyboard.press("Tab")
  const tuesday = rowSlots(page, shown[1] ?? "")
  await expect(slotButton(tuesday, 0)).toBeFocused()
  await expect(slotSearch(page, 2)).toBeHidden()
  await expect(slotButton(tuesday, 0)).toBeFocused()
  await expect(slotDish(monday, 2)).toHaveCount(0)

  // Enter held down: every `down` after the first is a repeat of the key.
  await page.keyboard.type(main.name)
  await awaitHighlighted(slotSearch(page, 0), main.name)
  await page.keyboard.down("Enter")
  await expect(slotSearch(page, 0)).toBeHidden()
  await expect(slotButton(tuesday, 0)).toBeFocused()
  await page.keyboard.down("Enter")
  await page.keyboard.down("Enter")
  await page.keyboard.up("Enter")
  await expect(slotButton(tuesday, 0)).toBeFocused()
  await expect(slotSearch(page, 0)).toBeHidden()
  await expect(slotDish(tuesday, 0)).toHaveText(main.name)
})
