/**
 * The body editor's „Előnézet” tab on the post form and on the page form,
 * against backend3 (parity EDIT-01; editor.md §12.1): a body that was just
 * typed is shown as the public site shows it, in a desktop window and on a
 * phone, before and after its save. It stays white under the dark theme, and
 * in a narrow window it scrolls in its own box, never the page. The guard of
 * `fixtures.ts` also proves that the Content-Security-Policy lets the
 * frame's stylesheet and fonts in.
 *
 * What a hostile body can do there, and the geometry, are tested in three
 * engines (`body-preview-engines.spec.ts`). It needs the seed account. The
 * post and the page are created through the API and deleted for good after
 * the test.
 */
import type { Page } from "@playwright/test"

import { openBody } from "./body-editor.ts"
import { expectPreviewShown, openPreview } from "./body-preview.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot } from "./image-field.ts"
import { noticeWith } from "./sonner-notices.ts"
import {
  createHiddenPage,
  expectPageFormRead,
  purgePages,
} from "./written-pages.ts"
import { createDraft, expectPostFormRead, purgePosts } from "./written-posts.ts"

/**
 * The two forms that have the body editor. `read` waits until the form has
 * read what it reads beside the record.
 */
const FORMS = [
  {
    name: "post",
    path: "posts",
    create: createDraft,
    read: (page: Page) => expectPostFormRead(page),
    purge: purgePosts,
  },
  {
    name: "page",
    path: "pages",
    create: (page: Page) => createHiddenPage(page, "E2E előnézet"),
    read: expectPageFormRead,
    purge: purgePages,
  },
] as const

/** What the running test has created, and how it goes for good. */
let written:
  | { readonly purge: typeof purgePosts; readonly ids: readonly number[] }
  | undefined

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const created = written
  written = undefined
  await created?.purge(page, created.ids)
})

/**
 * What the preview's frame shows.
 *
 * @param page - the test's page, with the preview open.
 * @returns the body's HTML, the width of the site's window, the text's size
 *   and whether it is in the admin's own Roboto.
 */
const shown = (page: Page) =>
  page.evaluate(() => {
    const frame = document.querySelector<HTMLIFrameElement>(
      "[data-testid=body-preview] iframe"
    )!
    const content = frame.contentDocument!.querySelector(".content > div")!
    return {
      html: content.innerHTML,
      window: frame.contentWindow!.innerWidth,
      text: getComputedStyle(content).fontSize,
      roboto: [...frame.contentDocument!.fonts].some(
        ({ family, status }) =>
          /^"?Roboto"?$/.test(family) && status === "loaded"
      ),
    }
  })

for (const { name, path, create, read, purge } of FORMS) {
  test(`the ${name} form shows a typed body as the site does, before its save and after it`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: "dark" })
    await signIn(page)
    const id = await create(page)
    written = { purge, ids: [id] }
    await page.goto(`/admin/${path}/${String(id)}`)
    const body = await openBody(page)
    await body.click()
    await page.keyboard.type("Árvíztűrő tükörfúrógép")
    await openPreview(page)
    const html = "<p>Árvíztűrő tükörfúrógép</p>"
    const desktop = { html, window: 1280, text: "18px", roboto: true }
    await expect.poll(() => shown(page)).toEqual(desktop)

    await page.getByRole("button", { name: "Telefon (500 px)" }).click()
    await expect
      .poll(() => shown(page))
      .toEqual({ html, window: 500, text: "16px", roboto: true })

    await expect(page.locator("html")).toHaveClass(/dark/)
    await expect(page.getByTitle("A tartalom előnézete")).toHaveCSS(
      "background-color",
      "rgb(255, 255, 255)"
    )
    await page.getByRole("button", { name: "Asztali (1280 px)" }).click()
    await page.setViewportSize({ width: 600, height: 800 })
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth
      )
    ).toBe(true)

    // The preview stays open through the save. After it the body that it shows
    // is the stored one, no longer a change of the form.
    const saved = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === `/api/admin/${path}/${id}` &&
        response.request().method() === "PUT"
    )
    await page
      .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
      .click()
    expect((await saved).status()).toBe(200)
    await expect(noticeWith(page, "Módosítva")).toBeVisible()
    await read(page)
    await expectPreviewShown(page)
    await expect.poll(() => shown(page)).toEqual(desktop)

    await page.reload()
    await openBody(page)
    await openPreview(page)
    await expect.poll(() => shown(page)).toEqual(desktop)
    await read(page)
  })
}
