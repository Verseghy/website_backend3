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
