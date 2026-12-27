/**
 * The E2E `test` with a guard that fails any test whose page reports a
 * Content-Security-Policy violation, a console error or an uncaught exception
 * (ADR 0004 "What must be true", ADR 0023 §6), and the sign-in helper of the
 * signed-in tests.
 *
 * CSP violations are collected twice on purpose: Chromium logs each one as a
 * console error, and the page's `securitypolicyviolation` events carry the
 * violated directive and the blocked URL, which make the failure readable.
 *
 * Chromium also logs every HTTP error answer of a request as a console error
 * ("Failed to load resource: the server responded with a status of 401"),
 * and Playwright reports those log entries like `console.error` calls. A test
 * of the signed-out flows expects such answers: `/api/admin/auth/me` answers
 * `401` while nobody is signed in, and `/api/admin/auth/login` answers `401`
 * to a wrong password. Such a test lists them in `expectedHttpErrors`, by
 * status and path; the guard then ignores exactly those log entries and
 * still fails on every other console error, a `401` of any other path
 * included. The default is none, so a signed-in test fails on any of them.
 *
 * One line is always ignored, the one about a script that a sandboxed frame
 * did not run: Playwright puts its own script into every frame, also into the
 * body editor's preview and the players in it, whose sandbox runs none
 * (editor.md §12.2). Without Playwright the browser writes no such line for a
 * body without scripts.
 *
 * Both `test`s of this file also remove a test's request handlers before its
 * browser context closes (`unguardedTest`, below), so every spec takes its
 * `test` from here, never from `@playwright/test`.
 */
import { test as base, expect, type Page } from "@playwright/test"

import { SEED_ACCOUNT } from "./seed-account.ts"
import { keepNotices } from "./sonner-notices.ts"

/** One CSP violation as the browser reports it. */
interface CspViolation {
  readonly directive: string
  readonly blockedURI: string
  readonly sourceFile: string
}

/** An HTTP error answer that a test expects the browser to log. */
export interface ExpectedHttpError {
  /** The status, for example 401. */
  readonly status: number
  /**
   * The request's path, for example `/api/admin/auth/me`, or an expression
   * that matches it, for the path of a record whose id the test learns only
   * when it runs.
   */
  readonly path: string | RegExp
}

declare global {
  interface Window {
    /** Filled by the init script below; read once the test body is done. */
    __cspViolations?: CspViolation[]
  }
}

/** Chromium's log line for a request that got an HTTP error answer. */
const FAILED_RESOURCE =
  /^Failed to load resource: the server responded with a status of (\d{3})\b/

/** Chromium's and WebKit's line for a script in a sandbox without scripts. */
const SANDBOXED_SCRIPT =
  /^Blocked script execution in '[^']*' because the document's frame is sandboxed/

/**
 * Whether a console error is one of the HTTP error answers a test expects.
 *
 * @param text - the console message's text.
 * @param url - the URL the message names as its location.
 * @param expected - the answers the test expects.
 * @returns `true` only for Chromium's failed-resource line of a listed
 *   status and path.
 */
export function isExpectedHttpError(
  text: string,
  url: string,
  expected: readonly ExpectedHttpError[]
): boolean {
  const match = FAILED_RESOURCE.exec(text)
  if (match === null || url === "") {
    return false
  }
  const status = Number(match[1])
  const path = new URL(url).pathname
  return expected.some(
    (answer) =>
      answer.status === status &&
      (typeof answer.path === "string"
        ? answer.path === path
        : answer.path.test(path))
  )
}

/**
 * Playwright's `test`, whose `context` fixture removes every request handler
 * of the context and of every page that the context had during the test,
 * closed pages included, once the test and its hooks are done, before the
 * context closes. `e2e/storage.spec.ts` takes this one, because it must not
 * have the guard of `test`; every other spec takes `test`, which is built on
 * it. `e2e/route-cleanup.spec.ts` holds both to this cleanup.
 *
 * Why: a handler that answers with `route.fetch()` reads the answer's body
 * from the context's request context, and `context.close()` frees those
 * bodies first, before it closes the pages. A handler that is between
 * `route.fetch()` and `response.json()` when a test ends (the admin asks
 * `/api/admin/auth/me` again on its own, so one may be in flight after the
 * last check) then throws "apiResponse.json: Response has been disposed", and
 * Playwright fails the test that has passed, or the next test in the same
 * worker, or the run with an error of that worker. Only the context's close
 * frees those bodies: a navigation, a reload or a closed page does not, so in
 * the middle of a test the handler is safe, and this cleanup at the end is
 * the whole fix.
 *
 * `unrouteAll({ behavior: "ignoreErrors" })` stops routing at once and
 * swallows what a handler still in flight throws after that; it is the
 * cleanup Playwright's own error message advises. Not `"wait"`, which lets
 * each running handler finish first: a handler that waits on something the
 * test never released, such as the held answers of `e2e/sign-in.spec.ts`
 * after an earlier check failed, would then hold the teardown until the time
 * limit and report a time-out instead of the real failure. The test is over
 * at that point, so nothing a handler still does belongs to what it checks;
 * a handler that throws while the test runs still fails it.
 */
export const unguardedTest = base.extend({
  // Playwright's `use` is named `runTest` here: in a function named
  // `context`, React's rules-of-hooks lint takes a call of `use` for the
  // React hook.
  context: async ({ context }, runTest) => {
    // Every page of the context, noted as it opens: `context.pages()` lists
    // only the open ones, but a handler of a page that the test closed (or
    // that closed itself, as a popup may) still runs, and still throws once
    // the context frees its bodies.
    const pages = new Set(context.pages())
    context.on("page", (page) => pages.add(page))
    await runTest(context)
    // A test that closed the context itself has nothing left to clean up:
    // its bodies were freed while it ran, and what a handler threw then
    // belongs to that test.
    if (context.isClosed()) {
      return
    }
    await Promise.all(
      [...pages].map((page) =>
        page
          .unrouteAll({ behavior: "ignoreErrors" })
          // On a closed page the call rejects with Playwright's "Target page,
          // context or browser has been closed" once it has already marked
          // the page's handlers to ignore their errors (playwright-core
          // 1.66: `RouteHandler.stop` runs before the call to the browser),
          // which is all this needs. On an open page an error is real.
          .catch((error: unknown) => {
            if (!page.isClosed()) {
              throw error
            }
          })
      )
    )
    await context.unrouteAll({ behavior: "ignoreErrors" })
  },
})

/**
 * The `test` of every admin spec: `unguardedTest` with the guard of this
 * file's documentation (`pageGuard`) and its `expectedHttpErrors` option,
 * and with notices that stay until the test closes them (`keepNotices` of
 * `sonner-notices.ts`, which says why).
 */
export const test = unguardedTest.extend<{
  expectedHttpErrors: readonly ExpectedHttpError[]
  pageGuard: void
}>({
  context: async ({ context }, runTest) => {
    await keepNotices(context)
    await runTest(context)
  },
  expectedHttpErrors: [[], { option: true }],
  pageGuard: [
    async ({ page, expectedHttpErrors }, use) => {
      const problems: string[] = []
      page.on("console", (message) => {
        if (
          message.type() === "error" &&
          !SANDBOXED_SCRIPT.test(message.text()) &&
          !isExpectedHttpError(
            message.text(),
            message.location().url,
            expectedHttpErrors
          )
        ) {
          problems.push(`console.error: ${message.text()}`)
        }
      })
      page.on("pageerror", (error) =>
        problems.push(`uncaught exception: ${error.message}`)
      )
      await page.addInitScript(() => {
        window.__cspViolations = []
        document.addEventListener("securitypolicyviolation", (event) => {
          window.__cspViolations?.push({
            directive: event.effectiveDirective,
            blockedURI: event.blockedURI,
            sourceFile: event.sourceFile,
          })
        })
      })

      await use()

      // The page may already be closed or mid-navigation; that is not a CSP signal.
      const violations = await page
        .evaluate(() => window.__cspViolations ?? [])
        .catch(() => [] as CspViolation[])
      for (const { directive, blockedURI, sourceFile } of violations) {
        problems.push(
          `CSP violation: ${directive} blocked ${blockedURI || "(inline)"} in ${sourceFile || "(document)"}`
        )
      }
      expect(problems, "the page reported CSP violations or errors").toEqual([])
    },
    { auto: true },
  ],
})

/**
 * Signs in with the seed account through the sign-in screen and waits for
 * the dashboard. It opens `/admin/login` directly, which asks no session
 * check, so a signed-in test sees no `401` at all.
 *
 * @param page - the test's page; its context then holds the session cookie.
 */
export async function signIn(page: Page): Promise<void> {
  await page.goto("/admin/login")
  await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
  await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
  await page.getByRole("button", { name: "Bejelentkezés" }).click()
  await expect(
    page.getByTestId("dashboard"),
    "the seed account did not sign in: run `LOCO_ENV=e2e cargo loco db seed` first"
  ).toBeVisible()
}

/**
 * Waits for a record's edit page: for its address, and for the title that a
 * person sees there, „... szerkesztése: ...”.
 *
 * The address alone is too early. It changes first, and the page before it
 * stays on screen until the edit page has been rendered. That page may be the
 * create form, which has the same tabs, inputs and buttons, or a list, whose
 * rows have „Törlés” too, so a click or a typed text could still reach it.
 *
 * @param page - the test's page.
 * @param address - the edit page's address, as `toHaveURL` takes it.
 */
export async function expectEditPage(
  page: Page,
  address: string | RegExp
): Promise<void> {
  await expect(page).toHaveURL(address)
  await expect(
    page.getByRole("heading", { name: / szerkesztése: / })
  ).toBeVisible()
}

export { expect }
