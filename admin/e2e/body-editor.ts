/**
 * The body editor of the post and the page form, as the E2E tests reach it.
 */
import { expect, type Locator, type Page } from "@playwright/test"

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
