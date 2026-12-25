/**
 * The admin's notices, sonner's toasts at the bottom and the top of the
 * screen, as the E2E tests find and close them.
 *
 * Every test finds a notice through {@link notices} or {@link noticeWith}
 * (ESLint refuses sonner's selector, and a pointer click on a „Bezárás”
 * outside a dialog, anywhere else under `e2e/`), and closes one with
 * {@link closeNotice} or {@link closeShownNotice}, never by clicking its
 * „Bezárás” with the pointer: in CI, such a click waited for a button that
 * did not hold still until the test's time ran out. The pointer on the
 * notices at the bottom spreads their stack, which gives each notice the
 * height that sonner measured when it appeared, and folds it again when it
 * leaves. A notice whose content grows after that measurement, such as a
 * delete's notice, whose „Visszavonás” shows only once the restore right is
 * known, so shrinks from the top under the pointer: its close button, at the
 * top corner, moves out from under the pointer, the stack folds, the button
 * comes back under it, and the stack spreads again, for as long as the
 * pointer stays. Playwright saw a button that never held still, or the
 * layout under the pointer instead of it.
 *
 * The keyboard reaches the button wherever it is drawn: the helpers focus it
 * and press Enter, as a person who uses the keyboard closes a notice, so no
 * position, no stack and no other element on the screen can take the press.
 * They still fail on a notice that never came, since they expect it on the
 * screen first.
 *
 * They fail on a press that does not close the notice only when the notice
 * outlasts their wait for its going ({@link CLOSED_WITHIN_MS}): a refusal,
 * which stays until it is closed, or a delete's notice, which stays 10
 * seconds, closed soon after it showed. Focus does not pause sonner's timer
 * (sonner 2.0.8 pauses it only while the pointer spreads the stack or presses
 * on it, or while the page is hidden), so a notice of 4 seconds, such as
 * „Visszaállítva: …”, may close by itself meanwhile, and for it the helpers
 * show only that it is gone. For the same reason, a notice that closes by
 * itself between the focus check and the press hands the focus back to the
 * element that had it before, and the press lands there; only a stall of
 * seconds, right there, lets that happen.
 */
import { expect, type Locator, type Page } from "@playwright/test"

/** The attribute that sonner gives each notice's element. */
const NOTICE_SELECTOR = "[data-sonner-toast]"

/**
 * How long a closed notice may take to go: well under the 10 seconds after
 * which a delete's notice goes by itself, so shorter than `expect`'s limit
 * (`playwright.config.ts`), which would pass a press that did nothing.
 */
const CLOSED_WITHIN_MS = 5_000

/** The accessible name of a notice's close button (`ra.action.close`). */
const CLOSE_LABEL = "Bezárás"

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
 * Closes a notice that is on the screen with its own „Bezárás”, reached
 * with the keyboard, and waits until the notice is gone.
 *
 * A notice stays 4 seconds, or 10 for a delete's notice with its
 * „Visszavonás”, and longer while the pointer is on it; a refusal stays until
 * it is closed. So a test closes a notice once it has checked it, so that the
 * notice of a later step, a bulk delete's included, is the only one of its
 * text, or the only one with „Visszavonás”, and a refusal is out of the way.
 *
 * @param notice - one notice, such as one of {@link noticeWith}; it must be
 *   on the screen (or come within the assertion's time), and be the only
 *   element that the locator finds.
 * @throws when the notice never shows, when the focus does not reach its
 *   close button, or when it is still there after the press (which a notice
 *   of 4 seconds may not be even when the press did nothing: the module
 *   documentation says why).
 */
export async function closeShownNotice(notice: Locator): Promise<void> {
  // The notice first, so that a notice that never came fails here, with
  // the locator in the message, instead of being "closed".
  await expect(notice).toBeVisible()
  const close = notice.getByRole("button", { name: CLOSE_LABEL, exact: true })
  // Focusing needs no position, unlike a click, which waits for the button
  // to hold still and checks that nothing else is under the pointer.
  // Checking the focus before Enter keeps the press from landing anywhere
  // else, such as on a dialog that held the focus inside it.
  await close.focus()
  await expect(close).toBeFocused()
  await notice.page().keyboard.press("Enter")
  await expect(notice).toHaveCount(0, { timeout: CLOSED_WITHIN_MS })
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
