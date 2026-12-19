/**
 * The dishes that the dish and canteen specs (`dishes.spec.ts`,
 * `dish-trash.spec.ts`, `canteen-day-form.spec.ts`,
 * `canteen-day-trash.spec.ts`) write themselves, beside the seeded ones of
 * `seed-canteen-days.ts`.
 *
 * - **Their names** start with „E2E” and end in random characters, so the
 *   tests that run beside each other find only their own dishes, and none is
 *   a seeded dish's name.
 * - **They are deleted for good after each test** ({@link purgeDishes}), in
 *   an `afterEach`, which runs also when a time limit cut the test off: a
 *   dish that stayed live would join the lists of the other tests, and one in
 *   the trash would fill the global trash. The server refuses the permanent
 *   delete of a dish that a canteen day uses, one in the trash included
 *   (DSH-04), so a test that puts its dishes on its days deletes the days for
 *   good first (`purgeCanteenDays` of `written-canteen-days.ts`).
 */
import { randomUUID } from "node:crypto"

import { expect, type Page } from "@playwright/test"

/**
 * A unique name for a written dish.
 *
 * @param start - the name's first words, which name the test's spec.
 * @returns the name, which ends in eight random characters.
 */
export function writtenDishName(start = "E2E étel"): string {
  return `${start} ${randomUUID().slice(0, 8)}`
}

/**
 * Deletes dishes for good, whether they are live, in the trash or already
 * gone.
 *
 * @param page - the page of the test, signed in as the seed account, an
 *   admin, and on a page of the admin, whose origin the requests carry.
 * @param ids - the dishes' ids.
 */
export async function purgeDishes(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const record = `/api/admin/dishes/${String(id)}`
    // `404` for a dish that the test itself moved already.
    const deleted = await page.request.delete(record, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${record}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}
