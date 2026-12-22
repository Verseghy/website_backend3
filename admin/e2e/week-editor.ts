/**
 * The week editor of „Heti étlap” as the E2E specs that save a week use it
 * (`canteen-weeks.spec.ts`, `canteen-week-keyboard.spec.ts`): a week that no
 * other test writes, its rows and their slots, the dishes that a spec writes
 * for it, and the save, whose days the spec deletes for good when it ends.
 *
 * - **Each spec has years of its own** ({@link openFreeWeek}), whose weeks
 *   hold neither a seeded day (`seed-canteen-days.ts`) nor one of the other
 *   specs' (`written-canteen-days.ts`), so the specs run beside each other.
 *   A random week of them, so that a week that an interrupted run left behind
 *   stops only the rare run that picks the same one.
 * - **What a spec writes joins one {@link WrittenWeek}**, which its
 *   `afterEach` gives to {@link purgeWrittenWeek}.
 */
import { randomInt } from "node:crypto"

import { expect, type Locator, type Page } from "@playwright/test"

import type { DishCourse } from "../src/bindings/DishCourse.ts"
import { purgeCanteenDays } from "./written-canteen-days.ts"
import { purgeDishes, writtenDishName } from "./written-dishes.ts"

/** The admin's path of the week view. */
export const WEEK_SCREEN = "/admin/canteen_weeks"

/** The index of a slot in its row. */
export type SlotIndex = 0 | 1 | 2

/** The labels of a row's three slots, in their order. */
const SLOTS = ["1. étel", "2. étel", "3. étel"] as const

/** The records that a spec's test has created, by table. */
export interface WrittenWeek {
  /** The ids of the days that its saves created. */
  readonly canteen_days: number[]
  /** The ids of its dishes. */
  readonly dishes: number[]
}

/** A dish that a spec wrote. */
export interface WrittenDish {
  /** Its id. */
  readonly id: number
  /** Its random name, which no other dish has. */
  readonly name: string
}

/** An empty week that is open in the editor. */
export interface FreeWeek {
  /** The week's path in the API, which its save is sent to. */
  readonly path: string
  /** Its Monday to Friday as the rows show them, `2031. 03. 04.`. */
  readonly shown: readonly string[]
}

/**
 * Deletes what a test wrote for good. The days first: no day then names the
 * dishes.
 *
 * @param page - the page of the test, signed in as the seed account.
 * @param written - the test's records.
 */
export async function purgeWrittenWeek(
  page: Page,
  { canteen_days, dishes }: WrittenWeek
): Promise<void> {
  await purgeCanteenDays(page, canteen_days)
  await purgeDishes(page, dishes)
}

/**
 * Creates a dish through the API; it joins `written`.
 *
 * @param page - the signed-in page.
 * @param course - its course.
 * @param written - the test's records.
 * @returns its id and its random name.
 */
export async function createDish(
  page: Page,
  course: DishCourse,
  written: WrittenWeek
): Promise<WrittenDish> {
  const name = writtenDishName()
  const response = await page.request.post("/api/admin/dishes", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { name, course },
  })
  expect(response.status(), `POST ${name}`).toBe(201)
  const { id } = (await response.json()) as { id: number }
  written.dishes.push(id)
  return { id, name }
}

/**
 * Opens a random week of the given years, which holds no day yet.
 *
 * @param page - the signed-in page.
 * @param from - the spec's first year.
 * @param to - its last year.
 * @returns the week's API path and its weekdays as the rows show them.
 */
export async function openFreeWeek(
  page: Page,
  from: number,
  to: number
): Promise<FreeWeek> {
  const year = randomInt(from, to + 1)
  // Every ISO year has at least 52 weeks, and these hold no day of another.
  const number = randomInt(2, 51)
  const path = `/api/admin/canteen-weeks/${String(year)}/${String(number)}`
  const read = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === path &&
      response.request().method() === "GET"
  )
  await page.goto(`${WEEK_SCREEN}/${String(year)}/${String(number)}`)
  const { weekdays } = (await (await read).json()) as {
    weekdays: { date: string; day: unknown }[]
  }
  expect(weekdays.map(({ day }) => day)).toEqual([null, null, null, null, null])
  return {
    path,
    shown: weekdays.map(({ date }) => `${date.replaceAll("-", ". ")}.`),
  }
}

/**
 * The group of a weekday's slots, which its row's heading names.
 *
 * @param page - the test's page.
 * @param shown - the weekday's date as the row shows it, `2031. 03. 04.`.
 * @returns the group.
 */
export function rowSlots(page: Page, shown: string): Locator {
  return page.getByRole("group", {
    name: new RegExp(shown.replaceAll(".", "\\.")),
  })
}

/**
 * The button of a slot, which says „Kiválasztás” on an empty slot and
 * „Csere” on a filled one.
 *
 * @param row - the row's group.
 * @param slot - the slot's index.
 * @returns the button.
 */
export function slotButton(row: Locator, slot: SlotIndex): Locator {
  return row.getByRole("button", {
    name: new RegExp(`^${SLOTS[slot]} (Kiválasztás|Csere)$`),
  })
}

/**
 * The dish that a slot of a row shows.
 *
 * @param row - the row's group.
 * @param slot - the slot's index.
 * @returns the locator of its chosen dish.
 */
export function slotDish(row: Locator, slot: SlotIndex): Locator {
  return row
    .getByRole("list", { name: SLOTS[slot], exact: true })
    .getByRole("listitem")
}

/**
 * The popup of a slot's search.
 *
 * @param page - the test's page.
 * @param slot - the slot's index.
 * @returns the popup, which its slot's label names.
 */
export function slotSearch(page: Page, slot: SlotIndex): Locator {
  return page.getByRole("dialog", { name: SLOTS[slot], exact: true })
}

/**
 * Waits until the open search highlights a dish, the first of the list once
 * the server has answered for its name, so that the next Enter picks it.
 *
 * @param popup - the search's popup ({@link slotSearch}).
 * @param name - the dish's name, which the search box holds.
 * @returns the search box, which has the focus.
 */
export async function awaitHighlighted(
  popup: Locator,
  name: string
): Promise<Locator> {
  const search = popup.getByRole("combobox", { name: "Keresés név szerint" })
  await expect(search).toBeFocused()
  await expect(search).toHaveValue(name)
  await expect(popup.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
  // The option names the dish and the days that use it; a dish of another
  // course than the slot's comes with „Új étel” for the name after it.
  await expect(popup.getByRole("option").first()).toHaveText(
    new RegExp(`^${name} \\d+ napon`)
  )
  return search
}

/**
 * Picks the highlighted dish with Enter ({@link awaitHighlighted}) and waits
 * until the popup has gone. A test of what the keys pressed right after Enter
 * do, while the popup still fades out, waits for the highlight alone.
 *
 * @param popup - the search's popup ({@link slotSearch}).
 * @param name - the dish's name, which the search box holds.
 */
export async function pickHighlighted(
  popup: Locator,
  name: string
): Promise<void> {
  const search = await awaitHighlighted(popup, name)
  await search.press("Enter")
  await expect(popup).toBeHidden()
}

/**
 * Sends a week save and waits for the server's answer; the days that it
 * created join `written`.
 *
 * @param page - the test's page.
 * @param send - what sends the save, such as a press of „Mentés”.
 * @param path - the week's API path.
 * @param written - the test's records.
 * @returns the saved week.
 */
export async function saveWeek(
  page: Page,
  send: () => Promise<void>,
  path: string,
  written: WrittenWeek
) {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === path &&
      response.request().method() === "PUT"
  )
  await send()
  const response = await answer
  expect(response.status()).toBe(200)
  const week = (await response.json()) as {
    weekdays: { day: { id: number; dish_ids: number[] } | null }[]
  }
  for (const { day } of week.weekdays) {
    if (day !== null && !written.canteen_days.includes(day.id)) {
      written.canteen_days.push(day.id)
    }
  }
  return week
}
