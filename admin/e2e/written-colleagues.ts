/**
 * The colleagues that E2E tests write themselves, beside the seeded ones of
 * `seed-colleagues.ts`.
 *
 * - **Their names** end in random characters, and hold none of the terms
 *   that `colleagues.spec.ts` searches for at the same time, over the same
 *   colleagues („próba”, „igazgató”).
 * - **The list is opened only searched** for such a name: one seeded
 *   colleague names an image that only `colleagues.spec.ts` writes, and the
 *   console guard fails on a missing one.
 * - **They are deleted for good after each test** ({@link purgeColleagues}),
 *   in an `afterEach`, which runs also when a time limit cut the test off: a
 *   colleague that stayed live would join the lists of the other tests, and
 *   one in the trash would fill the global trash. The purge also removes the
 *   files of the colleague's images (parity COL-05), so a written image does
 *   not stay behind in the E2E media root. No other record refers to a
 *   colleague, so nothing keeps one from going for good.
 */
import { randomUUID } from "node:crypto"

import { expect, type Page } from "@playwright/test"

/**
 * A unique name for a written colleague.
 *
 * @param start - the name's first words, which name the test's spec.
 * @returns the name, which ends in eight random characters.
 */
export function writtenColleagueName(start = "E2E munkatárs"): string {
  return `${start} ${randomUUID().slice(0, 8)}`
}

/**
 * Deletes colleagues for good, whether they are live, in the trash or
 * already gone.
 *
 * @param page - the page of the test, signed in as the seed account, an
 *   admin, and on a page of the admin, whose origin the requests carry.
 * @param ids - the colleagues' ids.
 */
export async function purgeColleagues(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const record = `/api/admin/colleagues/${String(id)}`
    // `404` for a colleague that the test itself moved already.
    const deleted = await page.request.delete(record, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${record}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}
