/**
 * The helpers of `sonner-notices.ts` in a real browser against backend3: a
 * notice stays for a test that comes to read it late, a delete's notice
 * closes with {@link closeNotice} once the stack, spread by a pointer that
 * rests on the notice's close button, has moved that button out from under
 * the pointer, and the helper fails on a notice that never came instead of
 * passing it by.
 *
 * The first test is the late one: Playwright's clock runs every timer that
 * the page sets for the next minute, so a notice that a timer takes away is
 * gone by then, on a fast machine as on a stalled one. Without
 * {@link keepNotices} it fails at the first notice.
 *
 * The second test puts the pointer where a click on „Bezárás” puts it, on a
 * notice that is taller than sonner measured it. A delete's notice is, since
 * its „Visszavonás” comes after sonner's measurement (in every local run so
 * far); the test adds a padding at the notice's bottom all the same, so that
 * it does not depend on that order: sonner measures a notice again only when
 * its props change. The pointer spreads the stack, which gives the notice the
 * measured height, so the notice shrinks from the top and its close button
 * moves down, away from the pointer (the module documentation of
 * `sonner-notices.ts` says more). The test checks that it did, where the
 * button stood while the stack was spread, before it closes the notice, and
 * fails when it did not, rather than pass as a test of a button that holds
 * still (after a sonner update that measures a notice again when its content
 * grows, say).
 *
 * The test does not make the CI failure happen every time. That failure also
 * needed the stack to fold again under the resting pointer, bringing the
 * button back, and to spread again, over and over, which depends on when
 * Chromium updates what lies under a pointer that does not move: in local
 * runs, the stack sometimes folded once and stayed folded, and sometimes went
 * on folding and spreading dozens of times a second. And a pointer click gets
 * through most of the time even then, between two moves (the ESLint rule of
 * `eslint.config.js` is what keeps such clicks out). What the test shows is
 * that the keyboard press closes the notice whose button the pointer has
 * moved, wherever the button is drawn, and only the notice: the label stays
 * in the trash, so the press was not „Visszavonás”.
 *
 * They need the seed account, an admin. The first two write a label each
 * (`written-labels.ts`), which ends in the trash, as those of the other tests
 * do; its name holds random characters, which the list is searched for.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, expectEditPage, signIn, test } from "./fixtures.ts"
import { closeNotice, noticeWith, undoDelete } from "./sonner-notices.ts"
import {
  deleteOpenLabel,
  expectLabelUsageShown,
  writtenLabelName,
} from "./written-labels.ts"

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/**
 * A label's row of the list on screen.
 *
 * @param page - the test's page.
 * @param name - the label's name.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/**
 * The bottom padding that makes the notice taller than sonner measured it:
 * 48 pixels more than sonner's own 16, well over the height of its close
 * button (20 pixels) and the strip above a spread notice that still counts
 * as on it (sonner's gap, 14 pixels), so the button leaves the pointer when
 * the stack spreads.
 */
const GROWTH = "64px"

/**
 * The attribute in which the page keeps where the close button stood, at
 * its lowest, while the stack was spread; the test's own, which sonner never
 * sets.
 */
const SPREAD_TOP = "data-e2e-spread-top"

/**
 * Creates a label through its form, and stays on its edit page.
 *
 * @param page - the signed-in page.
 * @returns the label's unique name.
 */
async function createLabel(page: Page): Promise<string> {
  const name = writtenLabelName(`${randomUUID().slice(0, 8)} értesítés`)
  await page.goto("/admin/labels/create")
  await page.getByRole("textbox", { name: /^Név/ }).fill(name)
  await page.locator('input[name="color"]').fill("#8E24AA")
  await button(page, "Mentés és szerkesztés").click()
  await expectEditPage(page, /\/admin\/labels\/\d+$/)
  return name
}

/**
 * Deletes a label with its row's „Törlés”, on the list searched for it. The
 * delete's notice stays open.
 *
 * @param page - the signed-in page.
 * @param name - the label's name.
 */
async function deleteFromList(page: Page, name: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q: name }))
  await page.goto(`/admin/labels?filter=${filter}`)
  await rowOf(page, name)
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  const dialog = page.getByRole("dialog")
  await expect(
    dialog.getByRole("heading", { name: `Törlöd ezt: „${name}”?` })
  ).toBeVisible()
  // Answered only once the question has read the label's usage, or that
  // read may be answered after the delete, with a 404 that fails the guard.
  await expectLabelUsageShown(dialog)
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog).toHaveCount(0)
  await expect(rowOf(page, name)).toHaveCount(0)
}

test("a notice is still there for a test that reads it a minute late", async ({
  page,
}) => {
  /** Longer than any notice stays for a person. */
  const late = 60_000
  await page.clock.install()
  await signIn(page)

  // A save's notice, which a person sees for 4 seconds.
  const name = await createLabel(page)
  await expect(noticeWith(page, "Létrehozva")).toBeVisible()
  await page.clock.runFor(late)
  await closeNotice(page, "Létrehozva")

  // A delete's, 10 seconds, with a button to press.
  await deleteOpenLabel(page)
  await page.clock.runFor(late)
  await undoDelete(page, `A lomtárba került: „${name}”.`)

  // A restore's, 4 seconds again.
  const restored = `Visszaállítva: „${name}”.`
  await expect(noticeWith(page, restored)).toBeVisible()
  await page.clock.runFor(late)
  await closeNotice(page, restored)

  // The label ends in the trash.
  await deleteFromList(page, name)
})

test("a delete's notice closes once the stack, spread by the pointer on its close button, has moved that button, and the record stays in the trash", async ({
  page,
}) => {
  await signIn(page)
  const name = await createLabel(page)
  await deleteFromList(page, name)

  // The notice with its „Visszavonás”, and the pointer on its „Bezárás”.
  const text = `A lomtárba került: „${name}”.`
  const notice = noticeWith(page, text)
  await expect(
    notice.getByRole("button", { name: "Visszavonás" })
  ).toBeVisible()
  // Taller than sonner measured it, whatever the order of „Visszavonás” and
  // the measurement: a spread stack gives the notice the measured height, so
  // it shrinks from the top by at least the 48 pixels that this padding adds
  // (sonner's notices are `box-sizing: border-box`), and its close button
  // moves down with its top.
  await notice.evaluate((element: HTMLElement, padding) => {
    element.style.paddingBottom = padding
  }, GROWTH)
  // The notice slides in, and sonner moves notices with transitions of their
  // transform and height (and the stack's): the pointer goes where the
  // button stands once those have ended, where a click puts it. A transition
  // that another one replaces rejects its `finished`, hence `allSettled`.
  await notice.evaluate(async (element: HTMLElement) => {
    const running = [
      ...element.getAnimations({ subtree: true }),
      ...(element.parentElement?.getAnimations() ?? []),
    ]
    await Promise.allSettled(running.map((animation) => animation.finished))
  })
  // Where the close button stands each time the stack spreads, the lowest
  // place kept. The stack may fold again at once and stay folded, so a poll
  // of the button's place can miss the spread: the observer reads it in the
  // spread's own layout instead (its callback runs before the next frame,
  // and reading a place lays the page out with the new attribute).
  await notice.evaluate(
    (element: HTMLElement, { spreadTop }) => {
      new MutationObserver(() => {
        const button = element.querySelector("[data-close-button]")
        if (element.dataset.expanded !== "true" || button === null) {
          return
        }
        const top = button.getBoundingClientRect().top
        const lowest = Number(element.getAttribute(spreadTop) ?? top)
        element.setAttribute(spreadTop, String(Math.max(top, lowest)))
      }).observe(element, {
        attributes: true,
        attributeFilter: ["data-expanded"],
      })
    },
    { spreadTop: SPREAD_TOP }
  )
  const close = notice.getByRole("button", { name: "Bezárás", exact: true })
  const box = await close.boundingBox()
  expect(box, "the close button's place").not.toBeNull()
  if (box === null) {
    return
  }
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)

  // The test's precondition: the stack spread under the pointer and moved
  // the close button below it, out from under the pointer.
  await expect
    .poll(
      async () => Number((await notice.getAttribute(SPREAD_TOP)) ?? box.y),
      {
        message:
          "the stack spreads under the pointer on „Bezárás” and moves the button out from under it; if it no longer does, this test no longer closes a moved button (sonner-notices.spec.ts)",
      }
    )
    .toBeGreaterThan(box.y + box.height)

  await closeNotice(page, text)

  await button(page, "Lomtár").click()
  await expect(rowOf(page, name)).toBeVisible()
})

test("closeNotice fails on a notice that never came", async ({ page }) => {
  await signIn(page)
  await expect(
    closeNotice(page, `Ilyen értesítés nincs ${randomUUID()}`)
  ).rejects.toThrow(/toBeVisible/)
})
