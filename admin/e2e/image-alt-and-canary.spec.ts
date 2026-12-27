/**
 * What the body editor asks before a save and what it says after one, in a
 * real browser against backend3:
 *
 * - **An image without an alternative text** (parity POS-C03; ADR 0013 §2,
 *   editor.md §4.5, §9 "Images without alt"). An imported body with such an
 *   image opens unchanged and with a text cursor, also when it ends with the
 *   image, and does not hold back a save of another field. The save of a
 *   changed body is refused in the page, without a request, and names the
 *   image. The keyboard alone writes the text and saves.
 * - **The drift canary** (parity EDIT-01; ADR 0013 §5, editor.md §7.7). The
 *   editor sends only bodies that the server keeps as they are, so the test
 *   adds a part that the server takes out to the request on its way. The
 *   answer is the server's own: the editor then shows the stored body, the
 *   form holds no change, an undo brings nothing back, and a notice says what
 *   happened until it is closed.
 *
 * It needs the seed account. The post is created through the API, its
 * imported body is written into the database, since the server's own routes
 * refuse one, and it is deleted for good after the test, with the image files
 * that the test put into its folder.
 */
import { copyFile, mkdir, rm } from "node:fs/promises"
import path from "node:path"
import { fileURLToPath } from "node:url"

import type { Locator, Page } from "@playwright/test"

import { openBody } from "./body-editor.ts"
import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { createMediaRoot, imageFixture } from "./image-field.ts"
import { closeNotice, noticeWith } from "./sonner-notices.ts"
import { createDraft, expectPostFormRead, purgePosts } from "./written-posts.ts"

/** The E2E server's folder of the posts' images. */
const POST_UPLOADS = fileURLToPath(
  new URL("../../target/media/e2e/public/uploads/posts/", import.meta.url)
)

/** Stands for the address of the post's image, which its id is in. */
const IMAGE_SRC = "{src}"

/** The posts that the running test has created. */
let written: number[] = []

test.beforeAll(createMediaRoot)

test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  await purgePosts(page, ids)
  for (const id of ids) {
    await rm(path.join(POST_UPLOADS, String(id)), {
      recursive: true,
      force: true,
    })
  }
})

/**
 * Creates a draft and gives it a stored body, as the import would.
 *
 * @param page - the signed-in page.
 * @param body - the body, without an apostrophe; each {@link IMAGE_SRC} in it
 *   becomes the address of an image that the server has.
 * @returns the draft's id and its stored body.
 */
async function importedDraft(
  page: Page,
  body: string
): Promise<{ readonly id: number; readonly stored: string }> {
  const id = await createDraft(page)
  written.push(id)
  const folder = path.join(POST_UPLOADS, String(id))
  await mkdir(folder, { recursive: true })
  await copyFile(imageFixture("gif/still.gif"), path.join(folder, "kep.gif"))
  const src = `/storage/uploads/posts/${id}/kep.gif`
  const stored = body.replaceAll(IMAGE_SRC, src)
  await updateOneRow(`UPDATE posts SET content = '${stored}' WHERE id = ${id}`)
  return { id, stored }
}

/**
 * Types at the end of a paragraph. It clicks there first: when the browser
 * gives an editable element the focus by itself, it puts its own cursor at the
 * start, and a key that comes at once is typed there.
 *
 * @param body - the editing surface.
 * @param paragraph - the paragraph's text, which one paragraph has.
 * @param text - what to type.
 */
async function typeAtEndOf(
  body: Locator,
  paragraph: string,
  text: string
): Promise<void> {
  await body.getByText(paragraph, { exact: true }).click()
  await body.press("End")
  await body.pressSequentially(text)
}

/** Saves with „Mentés és szerkesztés”. */
const save = (page: Page) =>
  page
    .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
    .click()

/**
 * Saves, and waits for the server's answer.
 *
 * @param page - the test's page, on the edit page of the post.
 * @param id - the post.
 * @returns what the save sent and what the server answered.
 */
async function saved(page: Page, id: number) {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/admin/posts/${id}` &&
      response.request().method() === "PUT"
  )
  await save(page)
  const response = await answer
  expect(response.status()).toBe(200)
  return {
    sent: response.request().postDataJSON() as Record<string, unknown>,
    answered: (await response.json()) as Record<string, unknown>,
  }
}

/** The post's body as the server serves it to the editor. */
async function servedBody(page: Page, id: number): Promise<unknown> {
  const response = await page.request.get(`/api/admin/posts/${id}/content`)
  return ((await response.json()) as { content: unknown }).content
}

test("an imported image without an alternative text holds back a changed body alone, until the keyboard gives it one", async ({
  page,
}) => {
  await signIn(page)
  const image = (alt = "") =>
    `<p><img src="${IMAGE_SRC}"${alt} style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>`
  const { id, stored } = await importedDraft(
    page,
    `<p>Az udvar:</p>${image(' alt="Az udvar"')}<p>A terem:</p>${image()}`
  )
  const puts: string[] = []
  page.on("request", (request) => {
    if (request.method() === "PUT") {
      puts.push(request.url())
    }
  })
  await page.goto(`/admin/posts/${id}`)

  // Another field alone: the body is not sent and stays as it was.
  await page.getByRole("textbox", { name: /^Rövid leírás/ }).fill("Két kép")
  const { sent } = await saved(page, id)
  expect(sent).toMatchObject({ description: "Két kép" })
  expect(sent).not.toHaveProperty("content")
  expect(await servedBody(page, id)).toBe(stored)

  // The body ends with an image, and still opens for typing.
  const body = await openBody(page)
  const badge = body
    .getByRole("group", { name: "2. kép" })
    .getByRole("button", { name: "Alt szöveg hiányzik", exact: true })
  await expect(badge).toBeVisible()
  await expect(
    page.getByRole("button", { name: "Félkövér", exact: true })
  ).toBeEnabled()
  await typeAtEndOf(body, "A terem:", " itt")

  // Refused in the page, from another tab too.
  await page.getByRole("tab", { name: "Tulajdonságok", exact: true }).click()
  await save(page)
  await expect(
    page.getByText("A(z) 2. képnek nincs alternatív szövege.")
  ).toBeVisible()
  await expect(badge).toBeFocused()
  expect(puts).toHaveLength(1)
  expect(await servedBody(page, id)).toBe(stored)

  // One key from the refusal to the text, and one Tab to the button.
  await page.keyboard.press("Enter")
  const dialog = page.getByRole("dialog", { name: "A kép alternatív szövege" })
  await expect(dialog.getByRole("textbox")).toBeFocused()
  await page.keyboard.type("A tornaterem")
  await page.keyboard.press("Tab")
  await page.keyboard.press("Enter")
  await expect(dialog).toBeHidden()
  await expect(badge).toHaveCount(0)
  await expect(page.getByText("nincs alternatív szövege")).toHaveCount(0)

  const changed = await saved(page, id)
  expect(changed.answered).not.toHaveProperty("normalized")
  const { content } = changed.sent
  expect(content).toContain("<p>A terem: itt</p>")
  expect(content).toContain('alt="A tornaterem"')
  expect(await servedBody(page, id)).toBe(content)
  await expectPostFormRead(page)
})

test("a part that the server takes out of a saved body is named in a notice, and is gone from the editor for good", async ({
  page,
}) => {
  await signIn(page)
  const { id } = await importedDraft(page, "<p>Az udvar:</p>")
  await page.goto(`/admin/posts/${id}`)
  const body = await openBody(page)
  await typeAtEndOf(body, "Az udvar:", " nyáron")

  // What an editor that no longer agrees with the server would send.
  const drifted =
    "<p>Az udvar: nyáron</p><p>Egy <mark>kiemelt</mark> szó<!-- titok --></p><marquee>fut</marquee>"
  await page.route(
    `**/api/admin/posts/${id}`,
    async (route, request) => {
      await route.continue({
        postData: JSON.stringify({
          ...(request.postDataJSON() as object),
          content: drifted,
        }),
      })
    },
    { times: 1 }
  )
  const { answered } = await saved(page, id)
  const stored = "<p>Az udvar: nyáron</p><p>Egy kiemelt szó</p>"
  expect(answered).toMatchObject({ normalized: { content: stored } })
  expect(await servedBody(page, id)).toBe(stored)

  const notice = noticeWith(
    page,
    "a szerver a mentéskor módosította a tartalmat"
  )
  await expect(notice.getByRole("listitem")).toHaveText([
    "1 nem engedélyezett elem a tartalmával együtt kimaradt",
    "1 rejtett megjegyzés kimaradt",
    "1 nem engedélyezett elem megszűnt; a szövege megmaradt",
  ])
  // Words only, nothing of what was sent.
  await expect(notice).not.toContainText(/mark|marquee|titok|fut/)
  await expect(body.locator("p")).toHaveText([
    "Az udvar: nyáron",
    "Egy kiemelt szó",
  ])

  // Neither an undo nor a redo reaches behind the stored body.
  await body.focus()
  await page.keyboard.press("Control+z")
  await page.keyboard.press("Control+Shift+z")
  await expect(body.locator("p")).toHaveText([
    "Az udvar: nyáron",
    "Egy kiemelt szó",
  ])

  // The form holds no change of the body, so the second save sends none, and
  // the one notice is still the first save's. (For a person, too, it stays
  // until it is closed: `src/resources/BodyChangesNotice.test.tsx`.)
  const { sent } = await saved(page, id)
  expect(sent).not.toHaveProperty("content")
  await expect(notice).toHaveCount(1)
  await closeNotice(page, "a szerver a mentéskor módosította a tartalmat")
  await expectPostFormRead(page)
})
