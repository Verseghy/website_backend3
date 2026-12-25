/**
 * The body editor of the post and the page form, as the E2E tests reach it.
 */
import { expect, type Locator, type Page } from "@playwright/test"
import type { TiptapEditorHTMLElement } from "@tiptap/core"

/**
 * Opens the „Tartalom” tab of the post or page form on screen.
 *
 * @param page - the test's page.
 * @returns the body editor's content, once the body is read and may be
 *   changed.
 */
export async function openBody(page: Page): Promise<Locator> {
  await page.getByRole("tab", { name: "Tartalom", exact: true }).click()
  const body = page.getByRole("textbox", { name: "Tartalom", exact: true })
  await expect(body).toHaveAttribute("contenteditable", "true")
  return body
}

/**
 * Waits until the editor has taken over a selection that a key press made.
 *
 * The browser changes the selection at the press, but tells the editor only
 * with its next frame (`selectionchange`), and the editor does not listen once
 * the focus has left it. A test that goes on to the toolbar within that frame,
 * as a person can only while the page hangs, would use the toolbar on the
 * selection before the press: the link form, say, would then ask for the text
 * of a new link. The page shows no sign of the editor's own selection, so this
 * reads it from the editor.
 *
 * @param body - the editing surface ({@link openBody}).
 * @param text - the selected text.
 */
export async function expectSelected(
  body: Locator,
  text: string
): Promise<void> {
  await expect
    .poll(
      () =>
        body.evaluate((element: TiptapEditorHTMLElement) => {
          const state = element.editor?.state
          return state?.doc.textBetween(
            state.selection.from,
            state.selection.to
          )
        }),
      { message: "the text that the editor holds as selected" }
    )
    .toBe(text)
}

/**
 * Puts the cursor at the end of its paragraph, of one line, with the End key.
 *
 * It presses the key until the editor holds the cursor there, which a second
 * press does not change. One press may be lost when the editor has only just
 * got the focus: 20 ms later it puts its own selection back over one that the
 * browser has not told it of yet ({@link expectSelected}).
 *
 * @param body - the editing surface ({@link openBody}), with its cursor or its
 *   selection in the paragraph.
 */
export async function pressEnd(body: Locator): Promise<void> {
  await expect
    .poll(
      async () => {
        await body.press("End")
        return body.evaluate((element: TiptapEditorHTMLElement) => {
          const selection = element.editor?.state.selection
          return (
            selection?.empty === true &&
            selection.$from.parentOffset === selection.$from.parent.content.size
          )
        })
      },
      { message: "the editor has the cursor at the end of the paragraph" }
    )
    .toBe(true)
}

/**
 * Clicks into a text of the body, such as a link's, until the editor holds its
 * cursor inside that text, with a part of it on either side.
 *
 * A click that gives the editor the focus may be lost like the key of
 * {@link pressEnd}. The cursor then stays where it was, and waiting does not
 * help: after a load that is the end of the body, and at the end of a link the
 * link form shows no address. The next click finds the editor with the focus.
 * It comes a second later, so that the editor does not take the two for a
 * double click.
 *
 * @param body - the editing surface ({@link openBody}).
 * @param text - the whole text, all of it in one format, which the body has
 *   once. Its middle must be inside it: one line, in an inline element.
 */
export async function clickInto(body: Locator, text: string): Promise<void> {
  await expect(async () => {
    await body.getByText(text, { exact: true }).click()
    await expect
      .poll(
        () =>
          body.evaluate((element: TiptapEditorHTMLElement) => {
            const selection = element.editor?.state.selection
            if (!selection?.empty || selection.$from.textOffset === 0) {
              return null
            }
            const { $from } = selection
            return $from.parent.child($from.index()).text
          }),
        {
          message: "the text that the editor has its cursor inside",
          timeout: 1_000,
        }
      )
      .toBe(text)
  }).toPass()
}

/**
 * Gives an image of the text the alternative text without which no save takes
 * it.
 *
 * @param page - the test's page.
 * @param image - the image.
 * @param alt - its alternative text.
 */
export async function describeImage(
  page: Page,
  image: Locator,
  alt: string
): Promise<void> {
  await image
    .getByRole("button", { name: "Alternatív szöveg", exact: true })
    .click()
  const dialog = page.getByRole("dialog", {
    name: "A kép alternatív szövege",
  })
  await dialog.getByRole("textbox", { name: "Alternatív szöveg" }).fill(alt)
  await dialog.getByRole("button", { name: "Mentés", exact: true }).click()
  await expect(dialog).toBeHidden()
}

/**
 * Saves the form with „Mentés és szerkesztés”.
 *
 * @param page - the test's page.
 * @param resource - the record's path below the admin API.
 * @returns the body that the save sent, which the server stored as it was.
 */
export async function savedBody(
  page: Page,
  resource: string
): Promise<unknown> {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === `/api/admin/${resource}` &&
      response.request().method() === "PUT"
  )
  await page
    .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
    .click()
  const response = await answer
  expect(response.status()).toBe(200)
  // A drift from what the editor sent would answer `normalized`.
  expect(await response.json()).not.toHaveProperty("normalized")
  const { content } = response.request().postDataJSON() as { content?: unknown }
  const served = await page.request.get(`/api/admin/${resource}/content`)
  expect(await served.json()).toEqual({ content })
  return content
}

/**
 * An image of a body as the editor stores it, a block of its own.
 *
 * @param src - its address.
 * @param alt - its alternative text.
 * @param width - its natural width in px, at most the column's 700, which it
 *   is also shown at.
 * @param height - its natural height in px.
 * @returns the stored HTML.
 */
export const storedImage = (
  src: string,
  alt: string,
  width: number,
  height: number
) =>
  `<p><img src="${src}" alt="${alt}" width="${width}" height="${height}" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: ${width}px"></p>`
