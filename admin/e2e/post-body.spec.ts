/**
 * The body of a post on the „Tartalom” tab in a real browser against backend3
 * (parity POS-C02; editor.md §4.5, §6 P-fix, §8.2): a body written with the
 * Hungarian toolbar, a heading and a table, goes out with the post's `PUT`
 * as the editor's stored HTML, which the server keeps byte for byte (no
 * `normalized` in the answer) and serves back unchanged through
 * `serve_content`; the page reads it back only after a reload, which the
 * editor then shows, and the form holds no change, so the next save sends no
 * body. A save knows the body that it stored, so the page reads no body after
 * its own save (editor.md §4.5).
 *
 * It needs the seed account. The post is created through the API, with the
 * index image that a create needs (POS-H13), and deleted for good after the
 * test (`written-posts.ts`); its title holds none of the terms that
 * `posts.spec.ts` searches for. The list is never opened.
 */
import { readFile } from "node:fs/promises"

import type { Page, Request } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import {
  expectPostFormRead,
  purgePosts,
  writtenPostTitle,
} from "./written-posts.ts"

/** The table's own style and its body's, as the editor writes them. */
const TABLE =
  '<table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group">'

/**
 * What the editor stores for the body that the test writes: a level 2
 * heading, a paragraph and the toolbar's new table (three rows of three
 * cells, the first a header row), with three cells filled.
 */
const BODY =
  "<h2>Órarend</h2><p>A heti órák:</p>" +
  `${TABLE}<tr><th>Nap</th><th>Óra</th><th></th></tr>` +
  "<tr><td>hétfő</td><td></td><td></td></tr>" +
  "<tr><td></td><td></td><td></td></tr></tbody></table>"

/** The posts that the running test has created. */
let written: number[] = []

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePosts(page, ids)
})

/**
 * Creates a draft without a body through the API, as the post form's create
 * does (the server's create takes no body).
 *
 * @param page - the signed-in page.
 * @returns the draft's id.
 */
async function createDraft(page: Page): Promise<number> {
  const buffer = await readFile(imageFixture("gif/still.gif"))
  const fields = JSON.stringify({
    title: writtenPostTitle(),
    description: null,
    date: "2026-12-01",
    label_ids: [],
    author_id: null,
    color: "#8E24AA",
    featured: false,
    published: false,
  })
  const response = await page.request.post("/api/admin/posts", {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
    multipart: {
      fields,
      file: { name: "kep.gif", mimeType: "image/gif", buffer },
    },
  })
  expect(response.status()).toBe(201)
  const { id } = (await response.json()) as { readonly id: number }
  written.push(id)
  return id
}

/**
 * Opens the „Tartalom” tab of the post form on screen.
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
 * Presses „Mentés és szerkesztés” and waits for the post's `PUT`.
 *
 * @param page - the test's page.
 * @param id - the post's id.
 * @returns the request and the answer's status and body.
 */
async function save(page: Page, id: number) {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/admin/posts/${id}` &&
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

test.describe("the body of a post", () => {
  test("a body with a heading and a table saves, serves back byte for byte and reloads without a change", async ({
    page,
  }) => {
    await signIn(page)
    const id = await createDraft(page)
    // The methods of the page's own requests for the post's body (those of
    // `page.request` are not the page's).
    const bodyReads: string[] = []
    page.on("request", (request) => {
      const { pathname } = new URL(request.url())
      if (pathname === `/api/admin/posts/${id}/content`) {
        bodyReads.push(request.method())
      }
    })
    await page.goto(`/admin/posts/${id}`)
    const body = await openBody(page)
    // A draft without a body opens empty, with the hint of an empty editor.
    await expect(body).toHaveText("")
    await expect(body.locator("[data-placeholder]")).toHaveAttribute(
      "data-placeholder",
      "Kezdd el írni a szöveget…"
    )

    await body.click()
    await page.keyboard.type("Órarend")
    await page
      .getByRole("button", { name: "2. szintű címsor", exact: true })
      .click()
    await page.keyboard.press("End")
    await page.keyboard.press("Enter")
    await page.keyboard.type("A heti órák:")
    await page.getByRole("button", { name: "Táblázat", exact: true }).click()
    await page
      .getByRole("menuitem", { name: "Táblázat beszúrása", exact: true })
      .click()
    // The cursor is in the first header cell; Tab goes to the next cell.
    await page.keyboard.type("Nap")
    await page.keyboard.press("Tab")
    await page.keyboard.type("Óra")
    await page.keyboard.press("Tab")
    await page.keyboard.press("Tab")
    await page.keyboard.type("hétfő")
    await expect(body.getByRole("heading", { level: 2 })).toHaveText("Órarend")
    await expect(body.getByRole("cell", { name: "hétfő" })).toBeVisible()

    const first = await save(page, id)
    expect(first.status).toBe(200)
    expect(sent(first.request).content).toBe(BODY)
    // The server stored it as sent: a drift would answer `normalized`.
    expect(first.body).not.toHaveProperty("normalized")

    // serve_content answers the stored bytes, which verify (editor.md §8.2).
    const served = await page.request.get(`/api/admin/posts/${id}/content`)
    expect(served.status()).toBe(200)
    expect(await served.json()).toEqual({ content: BODY })
    // Meanwhile the page shows what it saved, which it did not read back.
    await expect(body).toHaveAttribute("contenteditable", "true")
    await expect(body.getByRole("cell", { name: "hétfő" })).toBeVisible()
    expect(bodyReads).toEqual(["GET"])

    await page.reload()
    const reloaded = await openBody(page)
    await expect(reloaded.getByRole("heading", { level: 2 })).toHaveText(
      "Órarend"
    )
    await expect(reloaded.getByRole("table")).toBeVisible()
    await expect(
      reloaded.getByRole("columnheader", { name: "Nap" })
    ).toBeVisible()
    await expect(reloaded.getByRole("cell", { name: "hétfő" })).toBeVisible()
    // The reload reads the body and the link, which the cleanup must not
    // outrun.
    await expectPostFormRead(page)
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
    const again = await page.request.get(`/api/admin/posts/${id}/content`)
    expect(await again.json()).toEqual({ content: BODY })
  })
})
