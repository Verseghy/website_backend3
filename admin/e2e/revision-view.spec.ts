/**
 * Two versions of a post's body in the history panel, „Előzmények”, in a real
 * browser against backend3 (editor.md §12.3; ADR 0011 §4): the body that the
 * old admin had stored, with a script, an event handler and a form, and the
 * one that an editor saved after it.
 *
 * - The first is shown without any of the three, from the server's display
 *   copy, and nothing of it runs.
 * - The comparison names the word that changed.
 * - The link of the first gives its bytes as they are stored, in a file.
 *
 * Only the importer writes such a version, so the test writes it itself, a
 * copy of the draft's first one with another body and reason, as
 * `revision-refusal.spec.ts` does, whose documentation says what that needs.
 * What a frame may load and do is tested in three engines by
 * `revision-view-engines.spec.ts`.
 */
import { readFile } from "node:fs/promises"

import { insertOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { expectNewestInHistory } from "./history.ts"
import { createMediaRoot } from "./image-field.ts"
import { createDraft, expectPostFormRead, purgePosts } from "./written-posts.ts"

/** What a script of {@link LEGACY} logs. */
const RAN = "a script of the old body ran"

/**
 * A body as the old admin stored them, with Windows line ends, an entity and
 * a tag that is never closed, which any parser would write in another way.
 */
const LEGACY = [
  "<P>A tanév szeptember <b>elsején</b> kezdődik.&nbsp;</P>",
  `<script>console.log("${RAN}")</script>`,
  `<p onclick="console.log('${RAN}')">Gyertek!`,
  '<form action="/pages/a"><input name="nev"><button>Küldés</button></form>',
].join("\r\n")

/** What the editor types in its place. */
const CURRENT = "A tanév szeptember másodikán kezdődik."

/** The posts that the running test has created. */
let written: number[] = []

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePosts(page, ids)
})

test("shows the old admin's body without its script, compares it by words and gives its bytes as a file", async ({
  page,
}) => {
  const ran: string[] = []
  page.on("console", (message) => {
    if (message.text().includes(RAN)) {
      ran.push(message.text())
    }
  })
  await signIn(page)
  const id = await createDraft(page)
  written.push(id)
  // Revision 2: the draft's first one, with the old admin's body.
  await insertOneRow(
    "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, " +
      "schema_version, snapshot) SELECT entity_type, entity_id, 2, 'import_original', " +
      `schema_version, jsonb_set(snapshot, '{content}', to_jsonb($body$${LEGACY}$body$::text)) ` +
      `FROM revisions WHERE entity_type = 'posts' AND entity_id = ${String(id)} ` +
      "AND revision_no = 1"
  )

  // Revision 3: the body that the editor saves.
  await page.goto(`/admin/posts/${String(id)}`)
  await page.getByRole("tab", { name: "Tartalom", exact: true }).click()
  const body = page.getByRole("textbox", { name: "Tartalom", exact: true })
  await expect(body).toHaveAttribute("contenteditable", "true")
  await body.click()
  await page.keyboard.type(CURRENT)
  const saved = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/admin/posts/${String(id)}` &&
      response.request().method() === "PUT"
  )
  await page
    .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
    .click()
  expect((await saved).status()).toBe(200)

  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  await expectNewestInHistory(page, 3)

  // Both versions, each in a frame in which nothing is allowed.
  const versions = page.getByRole("region", { name: /^Tartalom/ })
  for (const [number, sentence] of [
    [2, "A tanév szeptember elsején kezdődik."],
    [3, CURRENT],
  ] as const) {
    const frame = versions.getByTitle(
      `Tartalom, ${String(number)}. változat: Új honlap`,
      { exact: true }
    )
    await expect(frame).toHaveAttribute("sandbox", "")
    const shown = frame.contentFrame()
    await expect(shown.getByText(sentence)).toBeVisible()
    await expect(
      shown.locator("script, form, input, button, [onclick]")
    ).toHaveCount(0)
  }
  // The first is not the original itself, which the panel says.
  await expect(
    versions.getByText(/^2\. változat: itt az importáláskor átalakított/)
  ).toBeVisible()
  await versions
    .getByTitle("Tartalom, 2. változat: Új honlap", { exact: true })
    .contentFrame()
    .getByText("Gyertek!")
    .click()

  // The one word that changed, and the paragraph that went.
  await versions.getByRole("button", { name: "Szöveg", exact: true }).click()
  await expect(versions.locator("iframe")).toHaveCount(0)
  await expect(versions.getByRole("deletion").first()).toHaveText(/elsején$/)
  await expect(versions.getByRole("insertion")).toHaveText(/másodikán$/)
  await expect(versions.getByRole("deletion").last()).toContainText("Gyertek!")

  // The file has the stored bytes, and the page stays.
  const download = page.waitForEvent("download")
  await page
    .getByRole("link", {
      name: "Eredeti tartalom letöltése (nem ellenőrzött): 2. változat",
      exact: true,
    })
    .click()
  const file = await download
  expect(file.suggestedFilename()).toBe(`posts-${String(id)}-revision-2.txt`)
  expect(await readFile(await file.path(), "utf8")).toBe(LEGACY)
  await expectPostFormRead(page)
  expect(ran).toEqual([])
})
