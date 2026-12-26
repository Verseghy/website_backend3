/**
 * The body editor's „Előnézet” tab, as the E2E tests reach it, and a page's
 * form over an answered API, for the specs that run in every engine.
 *
 * Why the API is answered: over plain `http://localhost` WebKit keeps no
 * `Secure` cookie, so it cannot sign in to the E2E server, and no server
 * stores the hostile body (`hostile-body.ts`) that these specs need. The
 * admin itself, its files and its Content-Security-Policy are the server's.
 */
import type { BrowserContext, Page } from "@playwright/test"

import { openBody } from "./body-editor.ts"
import { expect } from "./fixtures.ts"

/** A site that the preview shows: `PreviewSite` of `BodyPreview.tsx`. */
export type Site = "frontend2" | "angular"

/** The name of each site's button, which the frame's own name ends in. */
export const SITE_NAMES: Readonly<Record<Site, string>> = {
  frontend2: "Új honlap",
  angular: "Jelenlegi honlap",
}

/** Finds, in the frame's document, the element that holds the body. */
export const SITE_BODY: Readonly<Record<Site, string>> = {
  frontend2: ".content > div",
  angular: "article",
}

/** A moment, as the API writes one. */
const VERSION = "2026-12-01T10:00:00.000000Z"

/** An invented account that may edit pages and see their history (`MeResponse`). */
const ME = {
  pid: "00000000-0000-4000-8000-000000000001",
  name: "Próba Szerkesztő",
  email: "proba@example.org",
  scope: "admin",
  roles: [],
  permissions: ["edit pages"],
  is_admin: false,
  access: { pages: ["list", "show", "create", "edit", "history"] },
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
 * @param more - answers to other requests, by the method and the path, as
 *   `GET /api/admin/pages/1/revisions`.
 */
export async function answerPage(
  context: BrowserContext,
  content: string,
  more: Readonly<Record<string, unknown>> = {}
): Promise<void> {
  const answers: Readonly<Record<string, unknown>> = {
    "GET /api/admin/auth/me": ME,
    // A `204`: `null` is the answer without a body.
    "POST /api/admin/auth/refresh": null,
    "GET /api/admin/pages/1": PAGE,
    "GET /api/admin/pages/1/content": { content },
    ...more,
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
 * Opens „Előnézet” over the body on screen, which shows the coming site
 * first, and waits for its frame.
 *
 * @param page - the test's page, on the form's „Tartalom” tab.
 */
export async function openPreview(page: Page): Promise<void> {
  await page.getByRole("tab", { name: "Előnézet", exact: true }).click()
  await expectPreviewShown(page, "frontend2")
}

/**
 * Presses the button of a site in the open preview.
 *
 * @param page - the test's page, with „Előnézet” open.
 * @param site - the site.
 */
export async function chooseSite(page: Page, site: Site): Promise<void> {
  await page
    .getByRole("button", { name: SITE_NAMES[site], exact: true })
    .click()
}

/**
 * Waits until the open preview has its frame, by the name of the site that it
 * shows, with that site's document in it: there is none while the stored body
 * is read.
 *
 * @param page - the test's page, with „Előnézet” open.
 * @param site - the site that it shows.
 */
export async function expectPreviewShown(
  page: Page,
  site: Site
): Promise<void> {
  await expect(
    page.getByTitle(`A tartalom előnézete: ${SITE_NAMES[site]}`, {
      exact: true,
    })
  ).toBeAttached()
  await page.waitForFunction(
    (selector) =>
      document
        .querySelector<HTMLIFrameElement>("[data-testid=body-preview] iframe")
        ?.contentDocument?.querySelector(selector) != null,
    SITE_BODY[site]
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
