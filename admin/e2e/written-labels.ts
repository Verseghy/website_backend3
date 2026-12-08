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
import { expect, type Page } from "@playwright/test"

/** What every written label's name starts with. */
const WRITTEN = "Ω"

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
 * Deletes the label whose edit page is open, with „Törlés” and its question,
 * and waits for the list that follows.
 *
 * @param page - the test's page.
 */
export async function deleteOpenLabel(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Törlés", exact: true }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText(
    "Az elem a lomtárba kerül, onnan visszaállítható."
  )
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(page).toHaveURL(/\/admin\/labels(\?.*)?$/)
  await expect(page.getByText("A lomtárba került:")).toBeVisible()
}
