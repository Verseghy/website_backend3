/**
 * What an E2E test waits for before it ends with the history panel,
 * „Előzmények”, open on an edit page.
 *
 * After a save, the open panel reads the record's revision list and its
 * activity entries again, and once the list names the new revision, its
 * comparison, which follows the newest revision until the editor picks two,
 * reads that revision's fields (`GET .../revisions/{no}`). A test that ended
 * as soon as the save had answered, or as soon as the save's activity entry
 * showed, could end before one of those reads had been answered. Its
 * `afterEach` then moved the record out of the live ones, or deleted it for
 * good, the read answered `404`, as it should for such a record, and the page
 * guard of `fixtures.ts` failed the test on Chromium's console error. Such a
 * test waits for {@link expectNewestInHistory} last.
 */
import { expect, type Page } from "@playwright/test"

/**
 * Waits until the history panel shows the given revision, the record's
 * newest, in all three of its reads: the newest activity entry names it,
 * which the entries' read gives, and the comparison sets it against the one
 * before it, which the comparison shows only once the revision list has named
 * it and the fields of both have been read. Until the next save or pick, the
 * panel sends no read of its own after that.
 *
 * @param page - the test's page, with the history panel open.
 * @param newest - the number of the record's newest revision: the one that
 *   the test's last save wrote.
 */
export async function expectNewestInHistory(
  page: Page,
  newest: number
): Promise<void> {
  const revision = `${String(newest)}. változat`
  await expect(
    page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
      .first()
      .getByRole("cell", { name: revision, exact: true })
  ).toBeVisible()
  await expect(
    page
      .getByRole("table", { name: "Összehasonlítás", exact: true })
      .getByRole("columnheader", { name: `Utána: ${revision}`, exact: true })
  ).toBeVisible()
}
