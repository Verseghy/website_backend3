/**
 * The body editor's „Előnézet” tab, as the E2E tests reach it, and a page's
 * form over an answered API, for the specs that run in every engine.
 *
 * Why the API is answered: over plain `http://localhost` WebKit keeps no
 * `Secure` cookie, so it cannot sign in to the E2E server, and no server
 * stores the hostile body that `body-preview-engines.spec.ts` needs. The
 * admin itself, its files and its Content-Security-Policy are the server's.
 */
import type { BrowserContext, Page } from "@playwright/test"

import { openBody } from "./body-editor.ts"
import { expect } from "./fixtures.ts"

/** A moment, as the API writes one. */
const VERSION = "2026-12-01T10:00:00.000000Z"

/** An invented account that may edit pages (`MeResponse`). */
const ME = {
  pid: "00000000-0000-4000-8000-000000000001",
  name: "Próba Szerkesztő",
  email: "proba@example.org",
  scope: "admin",
  roles: [],
  permissions: ["edit pages"],
  is_admin: false,
  access: { pages: ["list", "show", "create", "edit"] },
  totp_enabled: false,
  version: VERSION,
}

/** An invented page (`PageResponse`). */
const PAGE = {
  id: 1,
  title: "Próbaoldal",
  slug: "probaoldal",
  internal_note: null,
  seo_description: null,
  published: false,
  public_url: "https://example.org/information/probaoldal",
  version: VERSION,
  updated_at: VERSION,
  has_menu_item: false,
}

/**
 * Answers the admin's API for one page, whose edit page is
 * `/admin/pages/1`, without the server.
 *
 * @param context - the test's browser context.
 * @param content - the page's stored body.
 */
export async function answerPage(
  context: BrowserContext,
  content: string
): Promise<void> {
  const answers: Readonly<Record<string, unknown>> = {
    "GET /api/admin/auth/me": ME,
    // A `204`: `null` is the answer without a body.
    "POST /api/admin/auth/refresh": null,
    "GET /api/admin/pages/1": PAGE,
    "GET /api/admin/pages/1/content": { content },
  }
  await context.route("**/api/admin/**", (route) => {
    const request = route.request()
    const name = `${request.method()} ${new URL(request.url()).pathname}`
    // A request that is not listed fails the test by its name.
    expect(Object.keys(answers)).toContain(name)
    const json = answers[name]
    return route.fulfill(json === null ? { status: 204 } : { json })
  })
}

/**
 * Opens „Előnézet” over the body on screen and waits for its frame.
 *
 * @param page - the test's page, on the form's „Tartalom” tab.
 */
export async function openPreview(page: Page): Promise<void> {
  await page.getByRole("tab", { name: "Előnézet", exact: true }).click()
  await expectPreviewShown(page)
}

/**
 * Waits until the open preview has its frame, with a document in it: there is
 * none while the stored body is read.
 *
 * @param page - the test's page, with „Előnézet” open.
 */
export async function expectPreviewShown(page: Page): Promise<void> {
  await page.waitForFunction(
    () =>
      document
        .querySelector<HTMLIFrameElement>("[data-testid=body-preview] iframe")
        ?.contentDocument?.querySelector(".content > div") != null
  )
}

/**
 * Opens the answered page's body in the editor.
 *
 * @param page - the test's page, whose context {@link answerPage} serves.
 * @returns the admin page's answer, with the headers that the server sent.
 */
export async function openAnsweredBody(page: Page) {
  const answer = await page.goto("/admin/pages/1")
  const body = await openBody(page)
  await expect(body.locator(".is-editor-empty")).toHaveCount(0)
  return answer!
}
