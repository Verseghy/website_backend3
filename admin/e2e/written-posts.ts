/**
 * The posts that E2E tests write, through the API or the post form, beside the
 * seeded ones of `seed-posts.ts`.
 *
 * - **Their titles** hold none of the terms that `posts.spec.ts` searches for
 *   at the same time, over the same posts.
 * - **They are deleted for good after each test** ({@link purgePosts}), in an
 *   `afterEach`, which runs also when a time limit cut the test off, before
 *   the test's authors: an author that a post has, live or in the trash,
 *   cannot be deleted for good (ADR 0011 §6). A post's purge takes its images
 *   with it, which the media folder of another checkout that shares the
 *   database does not have.
 */
import { randomUUID } from "node:crypto"

import { expect, type Page } from "@playwright/test"

/**
 * A unique title for a written post.
 *
 * @returns the title, which ends in eight random characters.
 */
export function writtenPostTitle(): string {
  return `E2E lomtárbejegyzés ${randomUUID().slice(0, 8)}`
}

/**
 * Deletes posts for good, whether they are live, in the trash or already
 * gone.
 *
 * @param page - the page of the test, signed in as the seed account.
 * @param ids - the posts' ids.
 */
export async function purgePosts(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const post = `/api/admin/posts/${id}`
    // `404` for a post that the test itself moved already.
    const deleted = await page.request.delete(post, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${post}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
}
