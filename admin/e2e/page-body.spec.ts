/**
 * The body of a page on the „Tartalom” tab in a real browser against
 * backend3 (parity PAGE-02, EDIT-01; editor.md §4.5, §6 P-fix, §8.2): a body
 * written with the Hungarian toolbar, a heading and a paragraph, goes out
 * with the page's `PUT` as the editor's stored HTML, which the server keeps
 * byte for byte (no `normalized` in the answer) and serves back unchanged
 * through `serve_content`; after a reload the editor shows it, and the form
 * holds no change, so the next save sends no body. A save knows the body
 * that it stored, so the page reads no body after its own save, as the post
 * form does (`post-body.spec.ts`).
 *
 * It needs the seed account. The page is created through the API, hidden,
 * and deleted for good after the test (`written-pages.ts`); its title holds
 * none of the terms that `pages.spec.ts` searches for.
 */
import type { Page, Request } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { expectPageFormRead, purgePages, writtenPage } from "./written-pages.ts"

/** What the editor stores for the body that the test writes. */
const BODY = "<h2>Nyitvatartás</h2><p>Hétköznap 12 és 15 óra között.</p>"

/** The pages that the running test has created. */
let written: number[] = []

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePages(page, ids)
})

/**
 * Creates a hidden page without a body through the API, as the page form's
 * create does (the server's create takes no body).
 *
 * @param page - the signed-in page.
 * @returns the page's id.
 */
async function createPage(page: Page): Promise<number> {
  const { title } = writtenPage("E2E oldaltörzs")
  const response = await page.request.post("/api/admin/pages", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    data: { title, slug: null, published: false },
  })
  expect(response.status()).toBe(201)
  const { id } = (await response.json()) as { readonly id: number }
  written.push(id)
  return id
}

/**
 * Opens the „Tartalom” tab of the page form on screen.
 *
 * @param page - the test's page.
 * @returns the body editor's editing surface, once the body is read and the
 *   surface may be changed.
 */
async function openBody(page: Page) {
  await page.getByRole("tab", { name: "Tartalom", exact: true }).click()
  const body = page.getByRole("textbox", { name: "Tartalom", exact: true })
  await expect(body).toHaveAttribute("contenteditable", "true")
  return body
}

/**
 * Presses „Mentés és szerkesztés” and waits for the page's `PUT`.
 *
 * @param page - the test's page.
 * @param id - the page's id.
 * @returns the request and the answer's status and body.
 */
async function save(page: Page, id: number) {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/admin/pages/${id}` &&
      response.request().method() === "PUT"
  )
  await page
    .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
    .click()
  const response = await answer
  return {
    request: response.request(),
    status: response.status(),
    body: (await response.json()) as Record<string, unknown>,
  }
}

/**
 * The JSON body that a request sent.
 *
 * @param request - the request.
 * @returns its body.
 */
const sent = (request: Request) =>
  request.postDataJSON() as Record<string, unknown>

test.describe("the body of a page", () => {
  test("a body with a heading saves, serves back byte for byte and reloads without a change", async ({
    page,
  }) => {
    await signIn(page)
    const id = await createPage(page)
    // The methods of the page's own requests for the page's body (those of
    // `page.request` are not the page's).
    const bodyReads: string[] = []
    page.on("request", (request) => {
      const { pathname } = new URL(request.url())
      if (pathname === `/api/admin/pages/${id}/content`) {
        bodyReads.push(request.method())
      }
    })
    await page.goto(`/admin/pages/${id}`)
    const body = await openBody(page)
    // A new page has the empty body, with the hint of an empty editor.
    await expect(body).toHaveText("")
    await expect(body.locator("[data-placeholder]")).toHaveAttribute(
      "data-placeholder",
      "Kezdd el írni a szöveget…"
    )

    await body.click()
    await page.keyboard.type("Nyitvatartás")
    await page
      .getByRole("button", { name: "2. szintű címsor", exact: true })
      .click()
    await page.keyboard.press("End")
    await page.keyboard.press("Enter")
    await page.keyboard.type("Hétköznap 12 és 15 óra között.")
    await expect(body.getByRole("heading", { level: 2 })).toHaveText(
      "Nyitvatartás"
    )

    const first = await save(page, id)
    expect(first.status).toBe(200)
    expect(sent(first.request).content).toBe(BODY)
    // The server stored it as sent: a drift would answer `normalized`.
    expect(first.body).not.toHaveProperty("normalized")

    // serve_content answers the stored bytes, which verify (editor.md §8.2).
    const served = await page.request.get(`/api/admin/pages/${id}/content`)
    expect(served.status()).toBe(200)
    expect(await served.json()).toEqual({ content: BODY })
    // Meanwhile the page shows what it saved, which it did not read back.
    await expect(body).toHaveAttribute("contenteditable", "true")
    await expect(body.getByRole("heading", { level: 2 })).toHaveText(
      "Nyitvatartás"
    )
    expect(bodyReads).toEqual(["GET"])

    await page.reload()
    const reloaded = await openBody(page)
    await expect(reloaded.getByRole("heading", { level: 2 })).toHaveText(
      "Nyitvatartás"
    )
    await expect(reloaded.getByRole("paragraph")).toHaveText(
      "Hétköznap 12 és 15 óra között."
    )
    await expectPageFormRead(page)
    expect(bodyReads).toEqual(["GET", "GET"])
    // A focus and a blur of the editor send what waits: nothing.
    await reloaded.click()
    await page.getByRole("tab", { name: "Tartalom", exact: true }).focus()

    // The form holds no change: the next save sends no body, and the
    // stored body stays as it was.
    const second = await save(page, id)
    expect(second.status).toBe(200)
    expect(sent(second.request)).not.toHaveProperty("content")
    expect(bodyReads).toEqual(["GET", "GET"])
    const again = await page.request.get(`/api/admin/pages/${id}/content`)
    expect(await again.json()).toEqual({ content: BODY })
  })
})
