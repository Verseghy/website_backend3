/**
 * The record picker's keys in a real browser against backend3 (parity
 * POS-F01, POS-H11): the author and the labels of a post, chosen on the
 * create form from the keyboard alone. What it offers and saves is
 * `post-forms.spec.ts`'s test and `src/resources/RecordPicker.test.tsx`'s.
 *
 * What only a browser shows: the popup fades out after Enter and Escape, and
 * the keys pressed meanwhile must act on the picker's button, not on the
 * closing popup. So the first test presses Tab right after them, with no wait
 * between the two: a check of the popup or of the focus there would hide the
 * defect. The second one holds Enter down, which the browser repeats.
 *
 * It needs the seed account, labels and authors. It saves nothing, so there
 * is nothing to delete afterwards.
 */
import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"

/**
 * The parts of the create form that the tests use.
 *
 * @param page - the test's page.
 * @returns the buttons of the two pickers, whatever they say; the lists of
 *   their chosen records; the colour picker, the next Tab stop after the
 *   author's button; and the open popup's search box.
 */
function form(page: Page) {
  const chosen = (label: string) =>
    page.getByRole("list", { name: label, exact: true }).getByRole("listitem")
  return {
    labels: page.getByRole("button", { name: /^Címkék Hozzáadás$/ }),
    chosenLabels: chosen("Címkék"),
    author: page.getByRole("button", { name: /^Szerző (Kiválasztás|Csere)$/ }),
    chosenAuthor: chosen("Szerző"),
    color: page.getByLabel("Szín kiválasztása", { exact: true }),
    search: page.getByRole("combobox", { name: "Keresés név szerint" }),
  }
}

/**
 * Signs in and opens the create form of the posts.
 *
 * @param page - the test's page.
 * @returns the parts of the form, as {@link form} gives them.
 */
async function openCreate(page: Page) {
  await signIn(page)
  await page.goto("/admin/posts/create")
  const parts = form(page)
  await expect(parts.author).toBeVisible()
  return parts
}

/**
 * Types a seeded record's name into the open popup, and waits until Enter
 * would choose that record.
 *
 * @param page - the test's page.
 * @param name - the record's name, which no other record's holds.
 */
async function typeName(page: Page, name: string) {
  await expect(form(page).search).toBeFocused()
  await page.keyboard.type(name)
  await expect(page.getByRole("option")).toHaveText([name])
  await expect(page.getByRole("listbox")).toHaveAttribute("aria-busy", "false")
}

test("goes on from the picker's button at once after Enter and Escape, while the popup still fades out", async ({
  page,
}) => {
  const { labels, chosenLabels, author, chosenAuthor, color, search } =
    await openCreate(page)

  // Escape closes the popup of several records, which stays open after Enter.
  await labels.focus()
  await page.keyboard.press("Enter")
  await typeName(page, "cukor")
  await page.keyboard.press("Enter")
  await expect(chosenLabels).toHaveText(["cukor"])
  await expect(search).toBeFocused()
  await page.keyboard.press("Escape")
  await page.keyboard.press("Tab")
  await expect(author).toBeFocused()
  // Not only for a moment: the closing popup does not take the focus back.
  await expect(search).toBeHidden()
  await expect(author).toBeFocused()

  // Escape on one record, which chooses nothing.
  await page.keyboard.press("Enter")
  await typeName(page, "Őz szakkör")
  await page.keyboard.press("Escape")
  await page.keyboard.press("Tab")
  await expect(color).toBeFocused()
  await expect(search).toBeHidden()
  await expect(color).toBeFocused()
  await expect(chosenAuthor).toHaveCount(0)

  // Enter chooses one record and closes the popup.
  await page.keyboard.press("Shift+Tab")
  await expect(author).toBeFocused()
  await page.keyboard.press("Enter")
  await typeName(page, "Őz szakkör")
  await page.keyboard.press("Enter")
  await page.keyboard.press("Tab")
  await expect(color).toBeFocused()
  await expect(search).toBeHidden()
  await expect(color).toBeFocused()
  await expect(chosenAuthor).toHaveText(["Őz szakkör"])
})

test("chooses once while Enter is held down, and does not open the popup again", async ({
  page,
}) => {
  const { labels, chosenLabels, author, chosenAuthor, search } =
    await openCreate(page)

  // Every `down` after the first is a repeat of the key. On one record the
  // first press chooses and closes, and the repeats reach the button.
  await author.focus()
  await page.keyboard.press("Enter")
  await typeName(page, "Őz szakkör")
  await page.keyboard.down("Enter")
  await expect(search).toBeHidden()
  await expect(author).toBeFocused()
  await page.keyboard.down("Enter")
  await page.keyboard.down("Enter")
  await page.keyboard.up("Enter")
  await expect(search).toBeHidden()
  await expect(author).toBeFocused()
  await expect(chosenAuthor).toHaveText(["Őz szakkör"])

  // On several records the popup stays open, and a repeat would take the
  // record off again.
  await labels.focus()
  await page.keyboard.press("Enter")
  await typeName(page, "zsák")
  await page.keyboard.down("Enter")
  await page.keyboard.down("Enter")
  await page.keyboard.up("Enter")
  await expect(chosenLabels).toHaveText(["zsák"])
  await expect(search).toBeFocused()
})
