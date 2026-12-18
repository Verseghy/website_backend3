/**
 * The events that E2E tests write themselves, beside the seeded ones of
 * `seed-events.ts`.
 *
 * - **Their titles** hold none of the terms that `events.spec.ts` searches
 *   for at the same time, over the same events.
 * - **They are deleted for good after each test** ({@link purgeEvents}), in
 *   an `afterEach`, which runs also when a time limit cut the test off: an
 *   event that stayed live would join the lists of the other tests, and one
 *   in the trash would fill the global trash. No other record refers to an
 *   event, so nothing keeps one from going for good.
 */
import { randomUUID } from "node:crypto"

import { expect, type Page } from "@playwright/test"

/**
 * A unique title for a written event.
 *
 * @param start - the title's first words, which name the test's spec.
 * @returns the title, which ends in eight random characters.
 */
export function writtenEventTitle(start = "E2E esemény"): string {
  return `${start} ${randomUUID().slice(0, 8)}`
}

/**
 * Deletes events for good, whether they are live, in the trash or already
 * gone.
 *
 * @param page - the page of the test, signed in as the seed account, an
 *   admin, and on a page of the admin, whose origin the requests carry.
 * @param ids - the events' ids.
 */
export async function purgeEvents(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const record = `/api/admin/events/${String(id)}`
    // `404` for an event that the test itself moved already.
    const deleted = await page.request.delete(record, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${record}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}
