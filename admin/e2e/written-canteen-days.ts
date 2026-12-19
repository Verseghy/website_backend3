/**
 * The canteen days that the canteen specs (`canteen-day-form.spec.ts`,
 * `canteen-day-trash.spec.ts`) write themselves, beside the seeded ones of
 * `seed-canteen-days.ts`.
 *
 * - **Their dates** are random days decades after the seed's, each spec in
 *   years of its own ({@link randomDay}), so the tests that run beside each
 *   other find only their own days, and the list's test
 *   (`canteen-days.spec.ts`) reads only the seed's.
 * - **They are deleted for good after each test** ({@link purgeCanteenDays}),
 *   in an `afterEach`, which runs also when a time limit cut the test off, and
 *   before the dishes that they name (`purgeDishes` of `written-dishes.ts`):
 *   the server refuses the permanent delete of a dish that a day uses, one in
 *   the trash included (DSH-04), and a day's permanent delete removes its
 *   links to its dishes (CAN-04).
 */
import { randomInt } from "node:crypto"

import { expect, type Page } from "@playwright/test"

/** The canteen days' endpoint. */
export const DAYS_PATH = "/api/admin/canteen-days"

/** A calendar day as the API sends it and as the admin shows it. */
export interface WrittenDay {
  /** `YYYY-MM-DD`. */
  readonly iso: string
  /** ADR 0021 §5's form, `2091. 03. 04.`. */
  readonly shown: string
}

/**
 * A random calendar day of the given years, which no seeded day and, most
 * likely, no other test's day has.
 *
 * Every month has its 1st to 28th, so any pick names a day. The server stores
 * no day after 2099 (`budapest::CHRONO_TZ_LAST_CHANGE_YEAR`).
 *
 * @param from - the first year.
 * @param to - the last year.
 * @returns the day as the API sends it and as the admin shows it.
 */
export function randomDay(from: number, to: number): WrittenDay {
  const pad = (value: number) => String(value).padStart(2, "0")
  const year = String(randomInt(from, to + 1))
  const month = pad(randomInt(1, 13))
  const day = pad(randomInt(1, 29))
  return { iso: `${year}-${month}-${day}`, shown: `${year}. ${month}. ${day}.` }
}

/**
 * Deletes canteen days for good, whether they are live, in the trash or
 * already gone.
 *
 * @param page - the page of the test, signed in as the seed account, an
 *   admin, and on a page of the admin, whose origin the requests carry.
 * @param ids - the days' ids.
 */
export async function purgeCanteenDays(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const record = `${DAYS_PATH}/${String(id)}`
    // `404` for a day that the test itself moved already.
    const deleted = await page.request.delete(record, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${record}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}
