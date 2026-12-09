/**
 * The authors that E2E tests write themselves, beside the seeded ones of
 * `seed-authors.ts`.
 *
 * - **Their names** hold none of the terms that `authors.spec.ts` searches
 *   for at the same time, over the same authors.
 * - **The list is opened only searched** for such a name: one seeded author
 *   has an image that only `authors.spec.ts` writes, and the console guard
 *   fails on a missing one.
 * - **They are deleted for good after each test** ({@link purgeAuthors}), in
 *   an `afterEach`, which runs also when a time limit cut the test off. An
 *   author with an image that stayed behind would fail the tests of every
 *   checkout that shares the database but not the media folder.
 */
import { randomUUID } from "node:crypto"

import { expect, type Page } from "@playwright/test"

/**
 * A unique name for a written author.
 *
 * @returns the name, which ends in eight random characters.
 */
export function writtenAuthorName(): string {
  return `E2E próbaszerző ${randomUUID().slice(0, 8)}`
}

/**
 * Deletes authors for good, whether they are live, in the trash or already
 * gone. No post may have one of them.
 *
 * @param page - the page of the test, signed in as the seed account.
 * @param ids - the authors' ids.
 */
export async function purgeAuthors(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const author = `/api/admin/authors/${id}`
    // `404` for an author that the test itself moved already.
    const deleted = await page.request.delete(author, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${author}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}
