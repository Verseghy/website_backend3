/**
 * A version of a post whose body the server refuses to show, in a real
 * browser against backend3 ("Mark it and warn before a revert", research:
 * DECISIONS R70 (D327); editor.md §4.5, §12.4; ADR 0108 §5): the history
 * panel, „Előzmények”, marks the version's body in the comparison with the
 * reason, „Visszaállítás erre a változatra” asks before it loads it, „Mégse”
 * loads nothing, and a confirmed load fills the form with the empty body,
 * which the save then stores as a revert of that version without a second
 * question: the answer was the warning.
 *
 * No admin route stores a body that the sanitiser refuses, so the test writes
 * the refused version itself, a copy of the draft's first revision whose body
 * nests deeper than the sanitiser's limit, with `psql` into the database of
 * the run's `DATABASE_URL`, or `backend3_e2e` while it is not set
 * (`database.ts`). It needs the seed account. The post is created
 * through the API, with the index image that a create needs (POS-H13), and
 * deleted for good after the test with its revisions (`written-posts.ts`); its
 * title holds none of the terms that `posts.spec.ts` searches for.
 */
import { readFile } from "node:fs/promises"

import type { Page } from "@playwright/test"

import { insertOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { expectNewestInHistory } from "./history.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import {
  expectPostFormRead,
  purgePosts,
  writtenPostTitle,
} from "./written-posts.ts"

/**
 * A body that nests deeper than the sanitiser's `max_nesting_depth` (256 in
 * every configuration), which its read refuses as `content_too_deep`.
 */
const TOO_DEEP = "<div>".repeat(300)

/** The reason of that refusal, in the body editor's words. */
const TOO_DEEP_REASON = "túl mélyen egymásba ágyazott"

/** The body that the test saves over the refused version. */
const CURRENT = "Jelenlegi szöveg"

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
 * does (the server's create takes no body): its revision 1.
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
 * Presses „Mentés és szerkesztés” and waits for the post's `PUT`.
 *
 * @param page - the test's page.
 * @param id - the post's id.
 * @returns the JSON body that the save sent, once it was answered `200`.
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
  expect(response.status()).toBe(200)
  return response.request().postDataJSON() as Record<string, unknown>
}

test.describe("a version whose body the server refuses", () => {
  test("is marked, asked about before its revert, and loaded only when confirmed", async ({
    page,
  }) => {
    // A create with its image, a write with `psql`, two saves, three questions
    // and the history's reads: about two thirds of the 30-second default on
    // its own, and more beside other tests and a busy database, so it gets
    // three times that.
    test.slow()
    await signIn(page)
    const id = await createDraft(page)
    // Revision 2: the draft's first revision with the refused body.
    await insertOneRow(
      "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, " +
        "schema_version, snapshot) SELECT entity_type, entity_id, 2, 'update', " +
        `schema_version, jsonb_set(snapshot, '{content}', to_jsonb('${TOO_DEEP}'::text)) ` +
        `FROM revisions WHERE entity_type = 'posts' AND entity_id = ${String(id)} ` +
        "AND revision_no = 1"
    )

    // Revision 3: the body that the post holds now.
    await page.goto(`/admin/posts/${String(id)}`)
    await page.getByRole("tab", { name: "Tartalom", exact: true }).click()
    const body = page.getByRole("textbox", { name: "Tartalom", exact: true })
    await expect(body).toHaveAttribute("contenteditable", "true")
    await body.click()
    await page.keyboard.type(CURRENT)
    expect((await save(page, id)).content).toBe(`<p>${CURRENT}</p>`)

    // The comparison of revisions 2 and 3 marks the body of revision 2 with
    // its reason, where an empty body would read „üres”.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await expectNewestInHistory(page, 3)
    const compared = page.getByRole("table", {
      name: "Összehasonlítás",
      exact: true,
    })
    await expect(
      compared.getByRole("row", { name: /^Tartalom / }).getByRole("cell")
    ).toHaveText([
      `a változat tárolt tartalma nem jeleníthető meg (${TOO_DEEP_REASON})`,
      `<p>${CURRENT}</p>`,
    ])

    // The revert asks first, and „Mégse” loads nothing.
    const revert = page.getByRole("button", {
      name: "Visszaállítás erre a változatra: 2. változat",
      exact: true,
    })
    const question = page.getByRole("dialog", {
      name: "A tartalom nem jeleníthető meg: 2. változat",
      exact: true,
    })
    await revert.click()
    await expect(question).toContainText(`(${TOO_DEEP_REASON})`)
    await question.getByRole("button", { name: "Mégse", exact: true }).click()
    await expect(question).toBeHidden()
    // Asked again, which reads the version from the server once more: a load
    // that the cancel had started would have reached the form by now.
    await revert.click()
    await expect(question).toBeVisible()
    // The open question hides the form from the accessibility tree.
    await expect(
      page.getByRole("textbox", {
        name: "Tartalom",
        exact: true,
        includeHidden: true,
      })
    ).toHaveText(CURRENT)
    await expect(page.getByText(/^Betöltve az űrlapba/)).toHaveCount(0)

    // Confirmed, the version comes with its empty body, and the save asks
    // nothing more: the body editor's own question stays away.
    await question
      .getByRole("button", { name: "Betöltés üres tartalommal", exact: true })
      .click()
    await expect(question).toBeHidden()
    await expect(
      page.getByText("Betöltve az űrlapba: 2. változat.", { exact: false })
    ).toBeVisible()
    await expect(body).toHaveText("")
    await expect(
      page.getByText("A betöltött változat tartalma üres", { exact: true })
    ).toHaveCount(0)
    // The first press saves: a question that held it back would send no PUT.
    const sent = await save(page, id)
    expect(sent).toMatchObject({ content: "<p></p>", revert_of: 2 })
    const served = await page.request.get(
      `/api/admin/posts/${String(id)}/content`
    )
    expect(await served.json()).toEqual({ content: sent.content })
    // The revert wrote revision 4, which the panel reads last.
    await expectNewestInHistory(page, 4)
    await expectPostFormRead(page)
  })
})
