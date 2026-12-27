/**
 * The labels that E2E tests write themselves, beside the seeded ones of
 * `seed-labels.ts`.
 *
 * The label list's tests run in parallel with the tests that write, over
 * the same labels. So a written label's name starts with Ω: the Greek
 * letters sort behind the whole Latin alphabet (`hu_icu`, ADR 0020 §4), and
 * the first pages, which those tests compare with each other, stay as they
 * are. A test never changes a seeded label.
 *
 * Each test moves its label to the trash at its end ({@link deleteOpenLabel}),
 * so a local E2E database does not gain a listed label with every run: the
 * list's tests ask to start it over once there are more than a page of 100.
 */
import { expect, type Locator, type Page } from "@playwright/test"

import { noticeWith } from "./sonner-notices.ts"

/** What every written label's name starts with. */
const WRITTEN = "Ω"

/** The question's line of how many live posts use one label, any number. */
const USAGE_LINE = /^Ezt a címkét \d+ élő bejegyzés használja\.$/

/**
 * A name for a written label.
 *
 * @param rest - the rest of the name; a test that creates a label makes it
 *   unique, because names are unique among live labels.
 * @returns the name, which sorts behind every seeded label's.
 */
export function writtenLabelName(rest: string): string {
  return `${WRITTEN} ${rest}`
}

/**
 * Waits until the open question of one label's delete says how many live
 * posts use the label, so that the test answers it only then.
 *
 * The question reads that number when it opens
 * (`src/resources/labels/LabelUsage.tsx`). Answered before the read is, the
 * delete races it: a server that answers the read after the delete answers
 * `404`, since the label is in the trash by then, the browser logs the failed
 * load, and the guard of `fixtures.ts` fails the test. A person, too, reads
 * the number before answering.
 *
 * @param dialog - the open question of a delete of one label; the question
 *   of a delete of several selected labels has a line of its own.
 */
export async function expectLabelUsageShown(dialog: Locator): Promise<void> {
  await expect(dialog.getByRole("status")).toHaveText(USAGE_LINE)
}

/**
 * Deletes the label whose edit page is open, with „Törlés” and its question,
 * once the question shows the label's usage ({@link expectLabelUsageShown}),
 * and waits for the list that follows and for the delete's notice, which stays
 * open: a test may press its „Visszavonás”.
 *
 * @param page - the test's page.
 */
export async function deleteOpenLabel(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Törlés", exact: true }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText(
    "Az elem a lomtárba kerül, onnan visszaállítható."
  )
  await expectLabelUsageShown(dialog)
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(page).toHaveURL(/\/admin\/labels(\?.*)?$/)
  await expect(noticeWith(page, "A lomtárba került:")).toBeVisible()
}
