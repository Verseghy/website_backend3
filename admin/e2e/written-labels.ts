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
 * Until labels can be deleted, a written label stays in the E2E database. CI
 * starts with an empty one; a local one gains a label with every run of
 * `label-forms.spec.ts`, and the list's tests ask to start it over once
 * there are more than a page of 100.
 */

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
