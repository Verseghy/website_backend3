/**
 * The notices at the bottom of the screen and the toolbar of a list's
 * selected rows, in a real browser against backend3: while the toolbar is
 * shown, the notices stand above it (`src/components/notification-clearance/`),
 * so the pointer reaches its „Törlés” whatever notices are open, and each
 * notice stays on the screen with its „Visszavonás”, which the pointer
 * reaches too.
 *
 * Each test deletes a row, which shows the notice with „Visszavonás” for 10
 * seconds, rests the pointer on that notice, which keeps it open, and within
 * those seconds ticks other rows and deletes them with the toolbar's
 * „Törlés”, clicked with the pointer: on the labels' and the pages' list in
 * a 1280 × 720 window, and on the pages' list in a phone's window, where the
 * toolbar stacks its buttons and the notices span the width, and where the
 * row's „Visszavonás” is also reached with the keyboard. The rows' own trash
 * is tested in `label-trash.spec.ts` and `page-trash.spec.ts`.
 *
 * The earlier notice stays open on purpose, so every notice is found by its
 * text, and its „Visszavonás” inside it: two of them are open at once.
 *
 * It needs the seed account, an admin. It writes labels (`written-labels.ts`),
 * which end in the trash, as those of the other tests do, and pages
 * (`written-pages.ts`), which it deletes for good after each test. Every name
 * and title holds random characters, which the list is searched for, so the
 * tests that run beside it find only their own records.
 */
import { randomUUID } from "node:crypto"

import type { Locator, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { noticeWith } from "./sonner-notices.ts"
import { expectLabelUsageShown, writtenLabelName } from "./written-labels.ts"
import { purgePages, writtenPage } from "./written-pages.ts"

/** The ids of the pages that the running test has created. */
let writtenPages: number[] = []

test.afterEach(async ({ page }) => {
  const ids = writtenPages
  writtenPages = []
  await purgePages(page, ids)
})

/**
 * Sends a create of the admin API with the page's session.
 *
 * @param page - the signed-in page.
 * @param path - the path below `/api/admin`.
 * @param data - the JSON body.
 * @returns the new record's id.
 */
async function create(page: Page, path: string, data: object): Promise<number> {
  const response = await page.request.post(`/api/admin${path}`, {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data,
  })
  expect(response.status(), `POST ${path}`).toBe(201)
  return ((await response.json()) as { id: number }).id
}

/** Three records that a test wrote for one list. */
interface WrittenRecords {
  /** What their names share, which the list's search finds. */
  readonly term: string
  /** Their names or titles. */
  readonly names: readonly string[]
}

/**
 * Creates three labels through the admin API; they end in the trash.
 *
 * @param page - the signed-in page.
 * @returns the labels.
 */
async function createLabels(page: Page): Promise<WrittenRecords> {
  const term = writtenLabelName(`${randomUUID().slice(0, 8)} eszköztár`)
  const names = ["a", "b", "c"].map((ending) => `${term} ${ending}`)
  for (const name of names) {
    await create(page, "/labels", { name, color: "#8E24AA" })
  }
  return { term, names }
}

/**
 * Creates three published pages through the admin API, and joins them to
 * {@link writtenPages}, which go for good after the test.
 *
 * @param page - the signed-in page.
 * @returns the pages.
 */
async function createPages(page: Page): Promise<WrittenRecords> {
  const { title: term } = writtenPage("E2E eszköztár oldal")
  const names = ["a", "b", "c"].map((ending) => `${term} ${ending}`)
  for (const title of names) {
    const id = await create(page, "/pages", {
      title,
      slug: null,
      internal_note: null,
      seo_description: null,
      published: true,
    })
    writtenPages.push(id)
  }
  return { term, names }
}

/** A list of the admin, and how a test writes its records. */
interface ListUnderTest {
  /** The list's path below `/admin`. */
  readonly path: string
  /** Creates three records, which only this test's search finds. */
  readonly create: typeof createLabels
  /**
   * Waits until the question of a row's delete has read what it reads when
   * it opens, before the test answers it: a read answered after the delete
   * would fail the guard (`expectLabelUsageShown`).
   */
  readonly questionRead: typeof expectLabelUsageShown
}

/** The labels' list. */
const LABELS: ListUnderTest = {
  path: "/admin/labels",
  create: createLabels,
  questionRead: expectLabelUsageShown,
}

/** The pages' list, whose question reads nothing. */
const PAGES: ListUnderTest = {
  path: "/admin/pages",
  create: createPages,
  questionRead: async () => {},
}

/**
 * A record's row of the list on screen.
 *
 * @param page - the test's page.
 * @param name - the record's name or title.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name, exact: true }) })

/** The toolbar of the selected rows. */
const toolbar = (page: Page) =>
  page.locator('[data-slot="card"]').filter({ hasText: "elem kijelölve" })

/**
 * Answers the open question of „Törlés” with yes.
 *
 * @param page - the test's page.
 * @param heading - the question.
 * @param questionRead - waits for what the question reads when it opens
 *   (`ListUnderTest.questionRead`), or nothing.
 */
async function confirmDelete(
  page: Page,
  heading: string,
  questionRead: typeof expectLabelUsageShown = async () => {}
): Promise<void> {
  const dialog = page.getByRole("dialog")
  await expect(dialog.getByRole("heading", { name: heading })).toBeVisible()
  await questionRead(dialog)
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog).toHaveCount(0)
}

/**
 * Expects a notice to stand wholly on the screen and above the toolbar.
 *
 * Retried, because the notice slides in, and moves up once the toolbar is
 * measured.
 *
 * @param page - the test's page.
 * @param shown - the notice.
 */
async function expectAboveToolbar(page: Page, shown: Locator): Promise<void> {
  const viewport = page.viewportSize()
  expect(viewport).not.toBeNull()
  await expect(async () => {
    const box = await shown.boundingBox()
    const bar = await toolbar(page).boundingBox()
    expect(box).not.toBeNull()
    expect(bar).not.toBeNull()
    if (box === null || bar === null || viewport === null) {
      return
    }
    expect(box.y).toBeGreaterThanOrEqual(0)
    expect(box.x).toBeGreaterThanOrEqual(0)
    expect(box.x + box.width).toBeLessThanOrEqual(viewport.width)
    expect(box.y + box.height).toBeLessThanOrEqual(bar.y)
  }).toPass({ timeout: 5_000 })
}

/**
 * Whether the pointer, at the middle of an element, reaches that element
 * and not one drawn over it.
 *
 * @param target - the element.
 * @returns `true` when the topmost element at its middle is it or inside it.
 */
async function reachedAtItsMiddle(target: Locator): Promise<boolean> {
  return target.evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect()
    const hit = element.ownerDocument.elementFromPoint(
      x + width / 2,
      y + height / 2
    )
    return hit !== null && element.contains(hit)
  })
}

/**
 * Deletes the first record with its row's „Törlés”, rests the pointer on
 * its notice, and ticks the two other rows; the notice then stands above
 * the toolbar, and the pointer reaches its „Visszavonás”.
 *
 * @param page - the signed-in page.
 * @param list - the list.
 * @returns the records' names and the first one's notice.
 */
async function deleteOneThenTickTwo(page: Page, list: ListUnderTest) {
  const { term, names } = await list.create(page)
  const filter = encodeURIComponent(JSON.stringify({ q: term }))
  await page.goto(`${list.path}?filter=${filter}`)
  for (const name of names) {
    await expect(rowOf(page, name)).toBeVisible()
  }
  const [first, ...others] = names

  await rowOf(page, first)
    .getByRole("button", { name: "Törlés", exact: true })
    .click()
  await confirmDelete(page, `Törlöd ezt: „${first}”?`, list.questionRead)
  await expect(rowOf(page, first)).toHaveCount(0)
  const rowNotice = noticeWith(page, `A lomtárba került: „${first}”.`)
  await expect(rowNotice).toBeVisible()
  // A pointer that rests on a notice keeps it open.
  await rowNotice.hover()

  // Within the notice's 10 seconds.
  for (const name of others) {
    await rowOf(page, name)
      .getByRole("checkbox", { name: "Sor kijelölése" })
      .click()
  }
  await expect(toolbar(page)).toContainText("2 elem kijelölve")
  await expect(rowNotice).toBeVisible()
  await expectAboveToolbar(page, rowNotice)
  const undo = rowNotice.getByRole("button", { name: "Visszavonás" })
  await expect(undo).toBeEnabled()
  // The pointer reaches it too: nothing, the toolbar included, is drawn
  // over its middle.
  expect(await reachedAtItsMiddle(undo)).toBe(true)
  return { names, rowNotice }
}

/**
 * Deletes the ticked rows with the toolbar's „Törlés”, clicked with the
 * pointer.
 *
 * @param page - the test's page.
 * @param names - the names of the ticked rows.
 * @param openNotice - a notice that must still be open at the click, or
 *   `null`.
 */
async function deleteTicked(
  page: Page,
  names: readonly string[],
  openNotice: Locator | null
): Promise<void> {
  const remove = toolbar(page).getByRole("button", {
    name: "Törlés",
    exact: true,
  })
  expect(await reachedAtItsMiddle(remove)).toBe(true)
  if (openNotice !== null) {
    await expect(openNotice).toBeVisible()
  }
  await remove.click()
  await confirmDelete(page, `Törlöd a kijelölt elemeket (${names.length})?`)
  for (const name of names) {
    await expect(rowOf(page, name)).toHaveCount(0)
  }
  const bulkNotice = noticeWith(page, `${names.length} elem a lomtárba került.`)
  await expect(bulkNotice).toBeVisible()
  await expect(
    bulkNotice.getByRole("button", { name: "Visszavonás" })
  ).toBeEnabled()
}

for (const [name, list] of [
  ["labels'", LABELS],
  ["pages'", PAGES],
] as const) {
  test(`on the ${name} list, a row's notice stands above the toolbar, whose „Törlés” the pointer reaches`, async ({
    page,
  }) => {
    await signIn(page)
    const { names, rowNotice } = await deleteOneThenTickTwo(page, list)
    await deleteTicked(page, names.slice(1), rowNotice)
  })
}

test.describe("in a phone's window", () => {
  test.use({ viewport: { width: 390, height: 844 } })

  test("on the pages' list, a row's notice stands above the toolbar, and its „Visszavonás” is reached with the keyboard too", async ({
    page,
  }) => {
    await signIn(page)
    const { names, rowNotice } = await deleteOneThenTickTwo(page, PAGES)
    const [first, ...others] = names

    // sonner's shortcut takes the focus to the notices, which keeps them
    // open; Tab goes on to the notice's close button, then to its
    // „Visszavonás”.
    const undo = rowNotice.getByRole("button", { name: "Visszavonás" })
    await page.keyboard.press("Alt+KeyT")
    await expect(async () => {
      await page.keyboard.press("Tab")
      await expect(undo).toBeFocused({ timeout: 500 })
    }).toPass({ timeout: 5_000 })
    await page.keyboard.press("Enter")
    await expect(noticeWith(page, `Visszaállítva: „${first}”.`)).toBeVisible()
    await expect(rowOf(page, first)).toBeVisible()

    // The two rows are still ticked, and the pointer reaches „Törlés” once
    // the answered notice is gone: while it leaves, sonner stretches the area
    // that takes the pointer to twice its height, over the toolbar.
    await expect(toolbar(page)).toContainText("2 elem kijelölve")
    await expect(rowNotice).toHaveCount(0)
    await deleteTicked(page, others, null)
  })
})
