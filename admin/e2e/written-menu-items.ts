/**
 * The menu items that E2E tests write themselves.
 *
 * - **They are deleted for good after each test** ({@link purgeMenuItems}),
 *   in an `afterEach`, which runs also when a time limit cut the test off:
 *   an item that stayed live would take a place in the one tree that the
 *   tests share, and one in the trash would fill the trash of the menu and
 *   the global trash. A page that an item refers to, live or in the trash,
 *   cannot go for good (ADR 0018 §2.5), so a test that links a page purges
 *   its items before the page.
 * - **Items under an item hold it back** (ADR 0018 §3.3): an item with live
 *   items under it is not deleted, and one with any item under it is not
 *   deleted for good. So the helper takes the items under an item first,
 *   and goes round again for an item that was refused while its own items
 *   were still there, whatever the order in which the test wrote them or
 *   moved them since.
 */
import { expect, type Page } from "@playwright/test"

/** The menu items' endpoint. */
const MENU_ITEMS_PATH = "/api/admin/menu-items"

/**
 * Deletes menu items for good, whether they are live, in the trash or
 * already gone, items under them first.
 *
 * @param page - the page of the test, signed in as the seed account, an
 *   admin, and on a page of the admin, whose origin the requests carry.
 * @param ids - the items' ids, in the order in which the test created them:
 *   the newest is taken first, since an item can only be created under an
 *   older one.
 */
export async function purgeMenuItems(
  page: Page,
  ids: readonly number[]
): Promise<void> {
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const headers = { Origin: new URL(page.url()).origin }
  let left = [...ids].reverse()
  // Each round takes at least the items that have none under them, so the
  // menu's two levels need two rounds; a move may have nested them in
  // another order, which a round more than the items covers.
  for (let round = 0; round <= ids.length && left.length > 0; round += 1) {
    const kept = new Set<number>()
    for (const id of left) {
      const record = `${MENU_ITEMS_PATH}/${String(id)}`
      // `404` for an item in the trash or gone already, `409` for one with
      // live items under it.
      const deleted = await page.request.delete(record, { headers })
      expect([200, 404, 409], `delete ${String(id)}`).toContain(
        deleted.status()
      )
      if (deleted.status() === 409) {
        kept.add(id)
      }
    }
    for (const id of left.filter((each) => !kept.has(each))) {
      const record = `${MENU_ITEMS_PATH}/${String(id)}`
      // `404` for an item gone already, `409` for one with an item under it.
      const purged = await page.request.post(`${record}/purge`, { headers })
      expect([204, 404, 409], `purge ${String(id)}`).toContain(purged.status())
      if (purged.status() === 409) {
        kept.add(id)
      }
    }
    left = left.filter((each) => kept.has(each))
  }
  expect(left, "every written menu item goes for good").toEqual([])
}
