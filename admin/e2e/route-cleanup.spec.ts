/**
 * The cleanup of request handlers in `fixtures.ts`: `unguardedTest`, and
 * `test`, which is built on it, remove every handler before the test's
 * context closes, so a handler that is still between `route.fetch()` and
 * `response.json()` when its test ends fails nothing.
 *
 * Closing a context frees the bodies that `route.fetch()` fetched before it
 * closes the pages, so such a handler then throws "apiResponse.json:
 * Response has been disposed". In the admin specs that happens only by
 * chance, when the admin asks `/api/admin/auth/me` again just as a test ends
 * (`e2e/user-trash.spec.ts` failed so in CI). Here each handler waits for
 * the context's `close` event on purpose, so the race happens every time.
 * With the cleanup, the error is ignored and every test passes. Without it,
 * or with the handlers of a closed page or of the context left out, the run
 * fails with that error, at the test or as an error of its worker. A
 * cleanup that waited for the handlers (`behavior: "wait"`) would wait for a
 * close that comes only after it, and the test would fail on its time limit.
 *
 * The requests go to a server of this file on a free port of 127.0.0.1, so
 * these tests need no backend3. Every test also passes the guard of
 * `fixtures.ts`, but the one that uses `unguardedTest`.
 */
import { createServer, type Server } from "node:http"
import type { AddressInfo } from "node:net"

import type { BrowserContext, Page } from "@playwright/test"

import { expect, test, unguardedTest } from "./fixtures.ts"

/** The path that the handlers route, a JSON answer of the server. */
const ROUTED_PATH = "/me"

/** The origin of this worker's server, `http://127.0.0.1:<port>`. */
let origin = ""
let server: Server | undefined

test.beforeAll(async () => {
  // An empty page at every other path, so that the page has an origin to
  // ask `/me` from and the browser's own requests (a favicon) get no error.
  server = createServer((request, response) => {
    if (request.url === ROUTED_PATH) {
      response.setHeader("content-type", "application/json")
      response.end(JSON.stringify({ email: "route-cleanup@example.org" }))
      return
    }
    response.setHeader("content-type", "text/html; charset=utf-8")
    response.end("<!doctype html><title>route cleanup</title>")
  })
  const listening = server
  await new Promise<void>((resolve) =>
    listening.listen(0, "127.0.0.1", resolve)
  )
  const { port } = listening.address() as AddressInfo
  origin = `http://127.0.0.1:${port}`
})

test.afterAll(async () => {
  const listening = server
  if (listening) {
    await new Promise<void>((resolve) => listening.close(() => resolve()))
  }
})

/**
 * Routes `/me` with a handler that fetches the server's answer, then holds
 * it until the test's context has closed, which happens only after the test,
 * and only then reads its body, which the close has freed by then.
 *
 * @param router - the page or the context whose handlers it joins.
 * @param context - the test's context, whose `close` event the handler
 *   waits for.
 * @returns `fetched`, which resolves with the status of the fetched answer
 *   once the handler holds it.
 */
async function holdAnswerUntilClose(
  router: Page | BrowserContext,
  context: BrowserContext
): Promise<{ fetched: Promise<number> }> {
  const closed = new Promise<void>((resolve) =>
    context.once("close", () => resolve())
  )
  let fetchedStatus = 0
  let markFetched = () => {}
  const fetched = new Promise<void>((resolve) => {
    markFetched = resolve
  })
  await router.route(`**${ROUTED_PATH}`, async (route) => {
    const response = await route.fetch()
    fetchedStatus = response.status()
    markFetched()
    await closed
    // Throws "Response has been disposed": the body went with the context.
    const body: unknown = await response.json()
    await route.fulfill({ response, json: body })
  })
  return { fetched: fetched.then(() => fetchedStatus) }
}

/**
 * Opens the server's page and asks `/me` from it, without waiting for the
 * answer: the handler holds it until the context closes, which ends the
 * request.
 *
 * @param page - the page that asks.
 */
async function askFromPage(page: Page): Promise<void> {
  await page.goto(`${origin}/`)
  await page.evaluate((path) => {
    void fetch(path).catch(() => undefined)
  }, ROUTED_PATH)
}

test("a page's handler that still holds a fetched answer at the end fails nothing", async ({
  context,
  page,
}) => {
  const { fetched } = await holdAnswerUntilClose(page, context)
  await askFromPage(page)
  expect(await fetched).toBe(200)
})

test("the handler of a page that the test closed fails nothing either", async ({
  context,
}) => {
  const tab = await context.newPage()
  const { fetched } = await holdAnswerUntilClose(tab, context)
  await askFromPage(tab)
  expect(await fetched).toBe(200)
  // `context.pages()` no longer lists the page, but its handler still runs.
  await tab.close()
})

unguardedTest(
  "a context's handler fails nothing in the test without the guard",
  async ({ context, page }) => {
    const { fetched } = await holdAnswerUntilClose(context, context)
    await askFromPage(page)
    expect(await fetched).toBe(200)
  }
)
