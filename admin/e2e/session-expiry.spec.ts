/**
 * The in-place sign-in in a real browser against backend3 (ADR 0006,
 * "Follow-up work": the admin must not drop an open page on a `401`; it
 * shows a sign-in dialog in place, then retries).
 *
 * The session ends the way it ends for an editor who left the tab for two
 * hours: the browser no longer sends a valid session cookie (the test
 * deletes it from its own browser context, which ends no other test's
 * session), and the next request answers `401`. Coming back to the tab,
 * react-query repeats ra-core's session check; its `401` from the real
 * `/api/admin/auth/me` opens the dialog over the unchanged page instead of
 * the sign-in page, the real `/api/admin/auth/login` signs the seed account
 * in again, and the check that waited is sent again and passes. The page's
 * element stays the same throughout. A save that meets the ended session
 * waits the same way: the label form keeps what was typed, and the save is
 * sent again after the sign-in and stores it.
 *
 * The last test counts what „Kilépés” sets off after a navigation met the
 * ended session: one navigation, no further `/auth/me`, no notification. It
 * slows the page's CPU down, because only a slow render leaves ra-core the
 * time to sign out over and over (`src/auth/sign-in-navigation.ts`).
 *
 * „Kilépés” posts `/auth/logout`, but only after this context's cookie is
 * gone: the request carries no session, the server answers `401` and ends
 * none. So nothing here ends a session on the server, and the file shares
 * the seed account with the other tests instead of joining
 * `e2e/sign-out.spec.ts`. It needs the seed account: `LOCO_ENV=e2e cargo
 * loco db seed` after the server has migrated `backend3_e2e`.
 */
import { randomBytes } from "node:crypto"

import type { Page } from "@playwright/test"

import { initials } from "../src/layout/initials.ts"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { notices } from "./sonner-notices.ts"
import { writtenLabelName } from "./written-labels.ts"

/** The cookie that carries the admin session (ADR 0006 §1). */
const SESSION_COOKIE = "__Host-admin_session"

// The `401` answers that an ended session gets, and that Chromium logs: the
// session check and the identity on the way back to the tab, the activity
// tracker's refresh on a click before the new sign-in, a wrong password,
// „Kilépés”'s sign-out without a session, and the save of a label. A list
// of more than one answer goes in Playwright's `[value, options]` form:
// Playwright reads any array whose second item is an object as that form,
// and would take the first answer for the list.
test.use({
  expectedHttpErrors: [
    [
      { status: 401, path: "/api/admin/auth/me" },
      { status: 401, path: "/api/admin/auth/refresh" },
      { status: 401, path: "/api/admin/auth/login" },
      { status: 401, path: "/api/admin/auth/logout" },
      { status: 401, path: /^\/api\/admin\/labels\/\d+$/ },
    ],
    { scope: "test" },
  ],
})

/**
 * Signs in, opens the about page, waits for its last session check and marks
 * its element, so that a test can tell the same element from a new one after
 * the session ended.
 *
 * @param page - the test's page.
 */
async function openMarkedAboutPage(page: Page): Promise<void> {
  await signIn(page)
  await page.goto("/admin/about")
  const about = page.getByTestId("about-page")
  await expect(about).toBeVisible()
  // The identity's `/auth/me` is the page's last one. While it is on its
  // way, a new session check shares it, and with the old cookie it would
  // still find the session that the test is about to end.
  await expect(page.getByRole("button", { name: "Profil" })).toHaveText(
    initials(SEED_ACCOUNT.name)
  )
  // React never touches an attribute it did not render; a remounted page
  // would come without it.
  await about.evaluate((element) => {
    element.setAttribute("data-e2e-mark", "before-the-session-ended")
  })
}

/**
 * Ends the session in this browser context and brings the tab back into
 * view, as a return to a tab left open for hours does.
 *
 * @param page - the test's page.
 */
async function endSessionAndReturn(page: Page): Promise<void> {
  await page.context().clearCookies({ name: SESSION_COOKIE })
  // What the browser fires on the document when the tab becomes visible
  // again; react-query refetches the session check on it.
  await page.evaluate(() => {
    document.dispatchEvent(new Event("visibilitychange", { bubbles: true }))
  })
}

/**
 * The id of this file's own label, created on the first run and edited by
 * every later one, so that a local database gains one label in all.
 *
 * @param page - the test's page, signed in.
 * @returns the label's id.
 */
async function ownLabel(page: Page): Promise<number> {
  const name = writtenLabelName("munkamenet-próba")
  // The written labels sort last, so they lead the descending list.
  const list = await page.request.get(
    "/api/admin/labels?perPage=100&sort=name&order=DESC"
  )
  const { data } = (await list.json()) as {
    data: { id: number; name: string }[]
  }
  const existing = data.find((label) => label.name === name)
  if (existing !== undefined) {
    return existing.id
  }
  const created = await page.request.post("/api/admin/labels", {
    data: { name, color: "#1E88E5" },
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
  })
  expect(created.status()).toBe(201)
  return ((await created.json()) as { id: number }).id
}

test.describe("the in-place sign-in when the session ends", () => {
  test("keeps a typed value in the label form and stores it after the sign-in", async ({
    page,
  }) => {
    await signIn(page)
    const id = await ownLabel(page)
    const labelPath = `/api/admin/labels/${id}`
    await page.goto(`/admin/labels/${id}`)
    const color = page.locator('input[name="color"]')
    // A colour that the last run did not store.
    const typed = `#${randomBytes(3).toString("hex")}`
    await color.fill(typed)

    await page.context().clearCookies({ name: SESSION_COOKIE })
    await page
      .getByRole("button", { name: "Mentés és szerkesztés", exact: true })
      .click()
    const dialog = page.getByRole("dialog", { name: "Lejárt a munkamenet" })
    await expect(dialog).toBeVisible()
    await expect(color).toHaveValue(typed)

    const saved = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === labelPath &&
        response.request().method() === "PUT" &&
        response.status() === 200
    )
    await dialog.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
    await dialog.getByRole("button", { name: "Bejelentkezés" }).click()
    await saved
    await expect(dialog).toBeHidden()
    await expect(color).toHaveValue(typed)
    expect(new URL(page.url()).pathname).toBe(`/admin/labels/${id}`)
    expect(await (await page.request.get(labelPath)).json()).toMatchObject({
      color: typed,
    })
  })

  test("asks for the password over the unchanged page and goes on after the sign-in", async ({
    page,
  }) => {
    await openMarkedAboutPage(page)
    await endSessionAndReturn(page)

    const dialog = page.getByRole("dialog", { name: "Lejárt a munkamenet" })
    await expect(dialog).toBeVisible()
    await expect(dialog.getByLabel("E-mail-cím")).toHaveValue(
      SEED_ACCOUNT.email
    )
    await expect(dialog.getByLabel("Jelszó")).toBeFocused()
    // The page behind it is the same element, still at its address.
    await expect(page.getByTestId("about-page")).toHaveAttribute(
      "data-e2e-mark",
      "before-the-session-ended"
    )
    expect(new URL(page.url()).pathname).toBe("/admin/about")

    // A wrong password keeps the dialog open with the one generic message.
    await dialog.getByLabel("Jelszó").fill("not the password")
    await dialog.getByRole("button", { name: "Bejelentkezés" }).click()
    await expect(dialog.getByRole("alert")).toHaveText(
      "Hibás e-mail-cím vagy jelszó."
    )

    const session = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/admin/auth/login" &&
        response.status() === 200
    )
    const accounts: number[] = []
    page.on("response", (response) => {
      if (new URL(response.url()).pathname === "/api/admin/auth/me") {
        accounts.push(response.status())
      }
    })
    await dialog.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
    await dialog.getByRole("button", { name: "Bejelentkezés" }).click()
    expect(await (await session).headerValue("set-cookie")).toMatch(
      /^__Host-admin_session=[^;]+; HttpOnly; Secure; SameSite=Strict; Path=\/; Max-Age=7200$/
    )
    await expect(dialog).toBeHidden()
    // Two answers with the account: the dialog's own check of who signed
    // in, and the session check that waited, sent again.
    await expect
      .poll(() => accounts.filter((status) => status === 200).length)
      .toBeGreaterThanOrEqual(2)

    // Never the sign-in page: the same page element at the same address.
    await expect(page.getByTestId("about-page")).toHaveAttribute(
      "data-e2e-mark",
      "before-the-session-ended"
    )
    expect(new URL(page.url()).pathname).toBe("/admin/about")
    // The new session is real: the next page opens without another sign-in.
    await page.getByRole("link", { name: "Irányítópult" }).click()
    await expect(page.getByTestId("dashboard")).toBeVisible()
  })

  test("signs out with the server's word and leads to the sign-in page when the user leaves the dialog", async ({
    page,
  }) => {
    await openMarkedAboutPage(page)
    await endSessionAndReturn(page)

    const dialog = page.getByRole("dialog", { name: "Lejárt a munkamenet" })
    await expect(dialog).toBeVisible()
    const signOut = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/admin/auth/logout" &&
        response.request().method() === "POST"
    )
    await dialog.getByRole("button", { name: "Kilépés" }).click()
    // The server's word that no session is left: the cookie is gone, so
    // there is none to end.
    expect((await signOut).status()).toBe(401)

    await expect(page.getByTestId("sign-in-page")).toBeVisible()
    expect(new URL(page.url()).pathname).toBe("/admin/login")
    await expect(dialog).toBeHidden()
  })

  test("leaves once, on a slow machine too, when a navigation opened the dialog", async ({
    page,
  }) => {
    await openMarkedAboutPage(page)
    await page.context().clearCookies({ name: SESSION_COOKIE })
    await page.getByRole("link", { name: "Irányítópult" }).click()
    const dialog = page.getByRole("dialog", { name: "Lejárt a munkamenet" })
    await expect(dialog).toBeVisible()

    const events: string[] = []
    page.on("response", (response) => {
      if (new URL(response.url()).pathname === "/api/admin/auth/logout") {
        events.push(`sign-out answered ${String(response.status())}`)
      }
    })
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/api/admin/auth/me") {
        events.push("session check")
      }
    })
    // Fires for client-side navigations too.
    page.on("framenavigated", (frame) => {
      events.push(`navigation to ${new URL(frame.url()).pathname}`)
    })
    const devtools = await page.context().newCDPSession(page)
    await devtools.send("Emulation.setCPUThrottlingRate", { rate: 4 })
    await dialog.getByRole("button", { name: "Kilépés" }).click()

    await expect(page.getByTestId("sign-in-page")).toBeVisible()
    expect(events).toEqual([
      "sign-out answered 401",
      "navigation to /admin/login",
    ])
    await expect(notices(page)).toHaveCount(0)
  })
})
