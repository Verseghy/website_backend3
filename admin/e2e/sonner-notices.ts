/**
 * The admin's notices, sonner's toasts at the bottom and the top of the
 * screen, as the E2E tests keep, find, close and answer them.
 *
 * **A notice stays until the test closes it, or leaves the page.** For a
 * person, most notices go by themselves after 4 seconds, and a delete's after
 * 10. A test that looks a moment later than that finds nothing, though the
 * notice was there: in CI, where the server, the browser and the test share a
 * few busy cores, „3 elem visszaállítva.” had come and gone before the test
 * asked for it. So the `test` of `fixtures.ts` stops sonner's timers in its
 * pages ({@link keepNotices}), and no time limit decides what a test sees. A
 * browser context that a test opens itself does not have that: a test that
 * reads a notice in one calls {@link keepNotices} on it first. The admin that
 * the tests run is the one that is shipped; only the browser's page answers
 * one question differently. So no E2E test can tell how long a notice stays
 * for a person: a check of that belongs in the admin's unit tests.
 *
 * **A test reads a notice by closing it**, with {@link closeNotice} or
 * {@link closeShownNotice}, or by pressing its „Visszavonás”, with
 * {@link undoDelete} or {@link undoShownDelete}. Since nothing else takes a
 * notice away, one that stays open is still there at the next step, and would
 * answer for a second notice of the same text that never came.
 *
 * Every test finds a notice through {@link notices} or {@link noticeWith},
 * and presses its buttons with the helpers above. ESLint refuses, anywhere
 * else under `e2e/`, sonner's selector, a `getByText` of a trash notice's
 * text, and a pointer click on a „Visszavonás” or on a „Bezárás” outside a
 * dialog; it does not know the texts of the other notices, so review keeps a
 * `getByText` of those out.
 *
 * In CI, a click on „Bezárás” waited for a button that did not hold still
 * until the test's time ran out. The pointer on the notices at the bottom
 * spreads their stack, which gives each notice the height that sonner
 * measured when it appeared, and folds it again when it leaves. A notice
 * whose content grows after that measurement, such as a delete's notice,
 * whose „Visszavonás” shows only once the restore right is known, so shrinks
 * from the top under the pointer: its close button, at the top corner, moves
 * out from under the pointer, the stack folds, the button comes back under
 * it, and the stack spreads again, for as long as the pointer stays.
 * Playwright saw a button that never held still, or the layout under the
 * pointer instead of it.
 *
 * „Visszavonás” is such a button too: it comes late, and it moves as the
 * notice grows for it and as another notice joins the stack.
 *
 * The keyboard reaches a button wherever it is drawn: the helpers focus it
 * and press Enter, as a person who uses the keyboard does, so no position, no
 * stack and no other element on the screen can take the press. They still
 * fail on a notice that never came, since they expect it on the screen first,
 * and on a press that does not close the notice, since it does not go by
 * itself. (`notices-above-toolbar.spec.ts` checks that the pointer reaches
 * „Visszavonás” above a toolbar.)
 */
import {
  expect,
  type BrowserContext,
  type Locator,
  type Page,
} from "@playwright/test"

/** The attribute that sonner gives each notice's element. */
const NOTICE_SELECTOR = "[data-sonner-toast]"

/** The accessible name of a notice's close button (`ra.action.close`). */
const CLOSE_LABEL = "Bezárás"

/** The name of the button of a delete's notice (`ra.action.undo`). */
const UNDO_LABEL = "Visszavonás"

/**
 * Makes the notices of a context's pages stay until something closes them,
 * by telling the pages that they are hidden.
 *
 * sonner stops the timer of every notice while `document.hidden` is true, so
 * that a person who looks at another tab finds the notices when they come
 * back (sonner 2.0.8: `isDocumentHidden`, which each notice reads when it
 * shows). Nothing else in the admin reads that property: react-query, which
 * asks whether the page is seen before it reads data again, reads
 * `document.visibilityState`, which stays `visible`. The browser itself goes
 * on drawing the page and running its timers.
 *
 * `sonner-notices.spec.ts` fails when a sonner update no longer stops its
 * timers this way.
 *
 * @param context - the browser context, before it opens a page. The `test`
 *   of `fixtures.ts` has done this for its own.
 */
export async function keepNotices(context: BrowserContext): Promise<void> {
  await context.addInitScript(() => {
    Object.defineProperty(document, "hidden", {
      configurable: true,
      get: () => true,
    })
  })
}

/**
 * Every notice on the screen, at the bottom and at the top.
 *
 * @param page - the test's page.
 * @returns the notices, which may be none.
 */
export const notices = (page: Page): Locator => page.locator(NOTICE_SELECTOR)

/**
 * The notices whose text holds `text`.
 *
 * @param page - the test's page.
 * @param text - the message or a part of it, which Playwright matches as
 *   its `hasText` does (a string anywhere in the text, case ignored), or a
 *   pattern.
 * @returns the matching notices; a test that expects one notice of that
 *   text gets a strict-mode error when there are two.
 */
export const noticeWith = (page: Page, text: string | RegExp): Locator =>
  notices(page).filter({ hasText: text })

/**
 * Presses a button of a notice with the keyboard, and waits until the notice
 * is gone: both of its buttons close it.
 *
 * @param notice - the one notice that the locator finds, on the screen or
 *   about to come.
 * @param label - the button's accessible name.
 * @throws when the notice never shows, when it has no such button, when the
 *   focus does not reach the button, or when the notice is still there after
 *   the press.
 */
async function pressInNotice(notice: Locator, label: string): Promise<void> {
  // The notice first, so that a notice that never came fails here, with
  // the locator in the message, instead of being "closed".
  await expect(notice).toBeVisible()
  const button = notice.getByRole("button", { name: label, exact: true })
  // Focusing needs no position, unlike a click, which waits for the button
  // to hold still and checks that nothing else is under the pointer.
  // Checking the focus before Enter keeps the press from landing anywhere
  // else, such as on a dialog that held the focus inside it.
  await button.focus()
  await expect(button).toBeFocused()
  await notice.page().keyboard.press("Enter")
  await expect(notice).toHaveCount(0)
}

/**
 * Closes a notice that is on the screen with its own „Bezárás”, reached
 * with the keyboard, and waits until the notice is gone.
 *
 * A test closes a notice once it has checked it, so that the notice of a
 * later step, a bulk delete's included, is the only one of its text, or the
 * only one with „Visszavonás”, and the notices do not pile up over the page.
 *
 * @param notice - one notice, such as one of {@link noticeWith}; it must be
 *   on the screen (or come within the assertion's time), and be the only
 *   element that the locator finds.
 * @throws when the notice never shows, when the focus does not reach its
 *   close button, or when it is still there after the press.
 */
export async function closeShownNotice(notice: Locator): Promise<void> {
  await pressInNotice(notice, CLOSE_LABEL)
}

/**
 * Expects the one notice that says `text`, closes it with its own
 * „Bezárás”, reached with the keyboard, and waits until it is gone
 * ({@link closeShownNotice}).
 *
 * @param page - the test's page.
 * @param text - the notice's message, or the part of it that only this
 *   notice holds, as {@link noticeWith} takes it.
 * @throws as {@link closeShownNotice} does, and when two notices hold the
 *   text.
 */
export async function closeNotice(
  page: Page,
  text: string | RegExp
): Promise<void> {
  await closeShownNotice(noticeWith(page, text))
}

/**
 * Presses „Visszavonás” in a delete's notice that is on the screen, reached
 * with the keyboard, and waits until that notice is gone. The restore's own
 * notice, or its refusal's, comes after the server's answer: the test reads
 * it next ({@link closeNotice}).
 *
 * @param notice - the one notice of the delete, of one record or of several,
 *   found by its text: a locator of every notice would find the restore's,
 *   too, which comes as this one goes.
 * @throws when the notice never shows or offers no „Visszavonás”, when the
 *   focus does not reach the button, or when the notice is still there after
 *   the press.
 */
export async function undoShownDelete(notice: Locator): Promise<void> {
  await pressInNotice(notice, UNDO_LABEL)
}

/**
 * Expects the one notice of a delete that says `text`, presses its
 * „Visszavonás” and waits until it is gone ({@link undoShownDelete}).
 *
 * @param page - the test's page.
 * @param text - the notice's message, as {@link noticeWith} takes it.
 * @throws as {@link undoShownDelete} does, and when two notices hold the
 *   text.
 */
export async function undoDelete(
  page: Page,
  text: string | RegExp
): Promise<void> {
  await undoShownDelete(noticeWith(page, text))
}
