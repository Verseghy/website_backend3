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
 * Creates a hidden page without a body through the API, as the page form's
 * create does (the server's create takes no body).
 *
 * @param page - the signed-in page.
 * @param start - the title's first words, as {@link writtenPage} takes them.
 * @returns the page's id, which the test deletes ({@link purgePages}).
 */
export async function createHiddenPage(
  page: Page,
  start: string
): Promise<number> {
  const { title } = writtenPage(start)
  const response = await page.request.post("/api/admin/pages", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { title, slug: null, published: false },
  })
  expect(response.status()).toBe(201)
  const { id } = (await response.json()) as { readonly id: number }
  return id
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

/**
 * Waits until a page's edit page has read the page's body, which the body
 * editor of the „Tartalom” tab opens for typing once it is read, also while
 * the tab is closed (`src/resources/FormTabs.tsx` keeps closed tabs
 * mounted). The body is read when the edit page opens or is reloaded, and
 * for a newer version of the page. A test calls it before it ends on such a
 * page, or before it moves the page to the trash there: its `afterEach`
 * deletes the page, and a read still under way would then answer `404`,
 * which the console guard reports (`fixtures.ts`).
 *
 * @param page - the test's page, on the edit page of a page.
 */
export async function expectPageFormRead(page: Page): Promise<void> {
  await expect(
    page.getByRole("textbox", {
      name: "Tartalom",
      exact: true,
      includeHidden: true,
    })
  ).toHaveAttribute("contenteditable", "true")
}
