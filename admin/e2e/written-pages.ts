/**
 * The pages that E2E tests write themselves, beside the seeded ones of
 * `seed-pages.ts`.
 *
 * - **Their titles** hold none of the terms that `pages.spec.ts` searches
 *   for at the same time, over the same pages.
 * - **They are deleted for good after each test** ({@link purgePages}), in
 *   an `afterEach`, which runs also when a time limit cut the test off: a
 *   page that stayed live would take its slug, and one in the trash would
 *   fill the global trash. A page that a menu item refers to, live or in the
 *   trash, cannot go for good (ADR 0018 §2.5), so a test that links one ends
 *   that link first.
 */
import { randomUUID } from "node:crypto"

import { expect, type Page } from "@playwright/test"

/**
 * A unique title for a written page, and the slug that the server makes
 * from it.
 *
 * @param start - the title's first words, which name the test's spec.
 * @returns the title, which ends in eight random characters, and its slug.
 */
export function writtenPage(start = "E2E oldal"): {
  title: string
  made: string
} {
  const title = `${start} ${randomUUID().slice(0, 8)}`
  return { title, made: title.toLowerCase().replaceAll(" ", "-") }
}

/**
 * Deletes pages for good, whether they are live, in the trash or already
 * gone. No menu item may refer to one of them.
 *
 * @param page - the page of the test, signed in as the seed account, an
 *   admin.
 * @param ids - the pages' ids.
 */
export async function purgePages(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const record = `/api/admin/pages/${String(id)}`
    // `404` for a page that the test itself moved already.
    const deleted = await page.request.delete(record, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${record}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}
