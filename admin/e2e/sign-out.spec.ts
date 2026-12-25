/**
 * Signing out in a real browser against backend3 (ADR 0006 §2, parity
 * AUTH-04): „Kijelentkezés” in the user menu ends the session on the server,
 * so the token that the browser held stops working, the browser drops its
 * cookie, and a protected page asks for a sign-in again; and the same
 * account's session in another browser ends with it. A page on another
 * origin of the same site cannot sign the admin out: the server refuses its
 * cookie-authenticated write (ADR 0006 §3, ADR 0044), while the admin's own
 * sign-out carries the admin origin. The own password change (ADR 0006 §6),
 * the forced one (§4) included, is here too, because it ends the account's
 * other sessions, and so is the own
 * account's save (§7), because the other tests sign in with the address that
 * it changes, with what is typed while it is under way (research: DECISIONS R89
 * (D406)), and turning two-factor sign-in on and off (§6), which ends the
 * other sessions too and makes the account's sign-ins ask for a code (§4),
 * which the test computes from the shown key, or one of the recovery codes
 * that turning it on and a new set show once (§6). Every test also passes
 * the CSP and console guard of `fixtures.ts`.
 *
 * Why its own Playwright project: logout ends every session of the account,
 * and the suite has one account, the seed account (ADR 0040), which every
 * other test signs in with, in parallel. `playwright.config.ts` runs this file
 * in the `sign-out` project, which starts after every other test has
 * finished, and the tests below run one after another.
 *
 * It needs the seed account: `LOCO_ENV=e2e cargo loco db seed` after the
 * server has migrated its database (the E2E CI job does both). The forced
 * password change also needs `psql` on the PATH, and writes the database of
 * the run's `DATABASE_URL`, or `backend3_e2e` while it is not set
 * (`database.ts`).
 */
import { createServer } from "node:http"

import type { Locator, Page, Response } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { STEP_MS, totpCode, wrongTotpCode } from "./totp.ts"

/** The cookie that carries the admin session (ADR 0006 §1). */
const SESSION_COOKIE = "__Host-admin_session"
/** The signed-in account's endpoint, which a revoked token gets 401 from. */
const ME = "/api/admin/auth/me"
/** The sign-out endpoint. */
const LOGOUT = "/api/admin/auth/logout"
/** The origin the E2E server serves the admin from (`config/e2e.yaml`). */
const ADMIN_ORIGIN = "http://localhost:5150"
/** A page served on another origin of the admin's site, and how to stop it. */
interface SiblingPage {
  /** The page's origin: `http://localhost:<port>`. */
  readonly origin: string
  /** Stops its server. */
  readonly close: () => Promise<void>
}

/**
 * Serves, on another origin of the same site (`localhost` on a free port),
 * a page whose script posts the logout to the admin: a no-cors `POST`, a
 * write that needs no CORS permission, which the browser sends with the
 * cookie and never lets the page read the answer of. Browsers send the
 * `SameSite=Strict` session cookie with it, as they do with the requests
 * of a sibling host such as the public site (ADR 0014).
 *
 * A real server on the loopback interface rather than a Playwright route:
 * Chromium's Local Network Access treats a page that a route fulfils as
 * coming from outside, and refuses its request to the loopback address of
 * the admin before it is sent. Port 0: no fixed port to share.
 *
 * @returns the page's origin and how to stop its server.
 */
async function serveSiblingPage(): Promise<SiblingPage> {
  const page = `<!doctype html><title>x</title><script>
    fetch("${ADMIN_ORIGIN}${LOGOUT}", {
      method: "POST",
      mode: "no-cors",
      credentials: "include",
    })
  </script>`
  const server = createServer((_request, response) => {
    response.setHeader("content-type", "text/html; charset=utf-8")
    response.end(page)
  })
  await new Promise<void>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve())
  )
  const address = server.address()
  if (address === null || typeof address === "string") {
    throw new Error("the sibling page's server has no TCP address")
  }
  return {
    origin: `http://localhost:${address.port}`,
    close: () =>
      new Promise<void>((resolve, reject) =>
        server.close((error) => (error ? reject(error) : resolve()))
      ),
  }
}

/**
 * Sets the seed account's `must_change_password` in the E2E database
 * (`config/e2e.yaml`): no admin route sets it on the own account.
 *
 * @param due - the new value.
 * @throws {Error} when `psql` is missing or did not update one account.
 */
async function setPasswordChangeDue(due: boolean): Promise<void> {
  await updateOneRow(
    `UPDATE users SET must_change_password = ${String(due)} WHERE email = '${SEED_ACCOUNT.email}'`
  )
}

test.describe.configure({ mode: "serial" })

test.describe("signing out", () => {
  // After the sign-out, a protected page asks /auth/me, which answers 401.
  test.use({ expectedHttpErrors: [{ status: 401, path: ME }] })

  test("a page on another origin of the same site cannot sign the admin out", async ({
    page,
    context,
  }) => {
    // ADR 0006 §3 as amended by ADR 0044: the browser attaches the session
    // cookie to a same-site page's write, so only the `Origin` check stops
    // it. Here, in a real browser: the page's logout carries the cookie and
    // its own origin, the server answers 403 and ends nothing. In this
    // project, because a check that let it through would end every session
    // of the seed account.
    await signIn(page)
    const sibling = await serveSiblingPage()
    const attacker = await context.newPage()
    try {
      const refused = attacker.waitForResponse(
        (response) => new URL(response.url()).pathname === LOGOUT
      )
      await attacker.goto(`${sibling.origin}/`)
      const answer = await refused
      // 403 is the `Origin` check: without the cookie the logout answers
      // 401, and the seed account meets the route's requirement, so the
      // browser did send the cookie with the sibling page's write and the
      // server refused it for its Origin. (Playwright shows neither the
      // request headers nor the body of a no-cors request; the server logs
      // the Origin it saw at WARN.)
      expect(answer.status()).toBe(403)
    } finally {
      await attacker.close()
      await sibling.close()
    }

    // The session holds: the admin still opens a protected page.
    await page.goto("/admin/about")
    await expect(page.getByTestId("about-page")).toBeVisible()
    await expect(page.getByTestId("sign-in-page")).toHaveCount(0)
  })

  test("signs out through the user menu and ends the session on the server", async ({
    page,
    context,
    request,
  }) => {
    await signIn(page)
    const token = (await context.cookies()).find(
      (cookie) => cookie.name === SESSION_COOKIE
    )?.value
    expect(token, `${SESSION_COOKIE} after the sign-in`).toBeTruthy()

    await page.getByRole("button", { name: "Profil" }).click()
    await expect(page.getByRole("menu")).toContainText(SEED_ACCOUNT.name)
    await expect(page.getByRole("menu")).toContainText(SEED_ACCOUNT.email)
    const logout = page.waitForResponse(
      (response) => new URL(response.url()).pathname === LOGOUT
    )
    await page.getByRole("menuitem", { name: "Kijelentkezés" }).click()

    const answer = await logout
    expect(answer.status()).toBe(204)
    expect(answer.request().method()).toBe("POST")
    // The browser sends the admin's own origin with the write, which the
    // server's `Origin` check of cookie-authenticated writes takes
    // (ADR 0006 §3, ADR 0044).
    expect(await answer.request().headerValue("origin")).toBe(ADMIN_ORIGIN)
    await expect(page.getByTestId("sign-in-page")).toBeVisible()
    expect(new URL(page.url()).pathname).toBe("/admin/login")
    // The answer's Set-Cookie deleted the cookie in the browser.
    const names = (await context.cookies()).map((cookie) => cookie.name)
    expect(names).not.toContain(SESSION_COOKIE)

    // The server revoked the token itself: sent again by hand, it opens
    // no session. A sign-out that only deleted the cookie would pass the
    // checks above and fail here.
    const replay = await request.get(ME, {
      headers: { Cookie: `${SESSION_COOKIE}=${token}` },
    })
    expect(replay.status()).toBe(401)

    // A protected page asks for a sign-in again.
    await page.goto("/admin/about")
    await expect(page.getByTestId("sign-in-page")).toBeVisible()
    await expect(page.getByTestId("about-page")).toHaveCount(0)
  })

  test("ends the account's session in another browser too", async ({
    page,
    browser,
    baseURL,
  }) => {
    // A second browser profile: its own cookie jar, its own session.
    const elsewhere = await browser.newContext({ baseURL })
    try {
      const otherPage = await elsewhere.newPage()
      await signIn(otherPage)
      await signIn(page)

      await page.getByRole("button", { name: "Profil" }).click()
      await page.getByRole("menuitem", { name: "Kijelentkezés" }).click()
      await expect(page.getByTestId("sign-in-page")).toBeVisible()

      // The other browser still holds its cookie, but the server no longer
      // accepts the session in it, so its next page asks for a sign-in.
      expect(
        (await elsewhere.cookies()).map((cookie) => cookie.name)
      ).toContain(SESSION_COOKIE)
      await otherPage.reload()
      await expect(otherPage.getByTestId("sign-in-page")).toBeVisible()
      await expect(otherPage.getByTestId("dashboard")).toHaveCount(0)
    } finally {
      await elsewhere.close()
    }
  })
})

test.describe("changing the own password", () => {
  /** The change's endpoint. */
  const CHANGE = "/api/admin/auth/change-password"
  /**
   * What the test changes the password to: the same on every run, so that
   * the hook below can undo the change.
   */
  const NEW_PASSWORD = `${SEED_ACCOUNT.password}-changed`

  // A wrong current password answers 401, and the same password again in the
  // forced change 422; Chromium logs both. Two answers, so in Playwright's
  // `[value, options]` form (session-expiry.spec.ts says why).
  test.use({
    expectedHttpErrors: [
      [
        { status: 401, path: CHANGE },
        { status: 422, path: CHANGE },
      ],
      { scope: "test" },
    ],
  })

  // Gives the seed account its password back, also after a failed test: the
  // next run signs in with it. A login that answers 401 means that the test
  // failed before the change.
  test.afterEach(async ({ playwright }) => {
    await setPasswordChangeDue(false)
    const api = await playwright.request.newContext({
      baseURL: ADMIN_ORIGIN,
      extraHTTPHeaders: { Origin: ADMIN_ORIGIN },
    })
    try {
      const login = await api.post("/api/admin/auth/token", {
        data: { email: SEED_ACCOUNT.email, password: NEW_PASSWORD },
      })
      if (login.status() === 401) {
        return
      }
      const { token } = (await login.json()) as { token: string }
      const restored = await api.post(CHANGE, {
        headers: { Authorization: `Bearer ${token}` },
        data: {
          current_password: NEW_PASSWORD,
          new_password: SEED_ACCOUNT.password,
        },
      })
      expect(restored.status()).toBe(204)
    } finally {
      await api.dispose()
    }
  })

  test("refuses a wrong current password at its input, then keeps only this browser signed in", async ({
    page,
    browser,
    baseURL,
  }) => {
    const elsewhere = await browser.newContext({ baseURL })
    try {
      const otherPage = await elsewhere.newPage()
      await signIn(otherPage)
      await signIn(page)
      await page.getByRole("button", { name: "Profil" }).click()
      await page.getByRole("menuitem", { name: "Jelszó módosítása" }).click()
      const form = page.getByTestId("change-password-page")
      const current = form.locator('input[name="current_password"]')
      const submit = form.getByRole("button", { name: "Jelszó módosítása" })

      await current.fill("not the password")
      await form.locator('input[name="new_password"]').fill(NEW_PASSWORD)
      await form.locator('input[name="repeated_password"]').fill(NEW_PASSWORD)
      await submit.click()
      await expect(form.getByText("A jelenlegi jelszó hibás.")).toBeVisible()
      await expect(current).toHaveAttribute("aria-invalid", "true")
      await expect(page.getByRole("dialog")).toHaveCount(0)

      const changed = page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === CHANGE &&
          response.status() === 204
      )
      await current.fill(SEED_ACCOUNT.password)
      await submit.click()
      expect(await (await changed).headerValue("set-cookie")).toMatch(
        /^__Host-admin_session=[^;]+; HttpOnly; Secure; SameSite=Strict; Path=\/; Max-Age=7200$/
      )
      await expect(page.getByText("A jelszavad megváltozott.")).toBeVisible()

      // The new cookie opens the next page; the other browser's is void.
      await page.goto("/admin/about")
      await expect(page.getByTestId("about-page")).toBeVisible()
      await otherPage.reload()
      await expect(otherPage.getByTestId("sign-in-page")).toBeVisible()
    } finally {
      await elsewhere.close()
    }
  })

  test("comes before every page when the account must change it", async ({
    page,
  }) => {
    await setPasswordChangeDue(true)
    await page.goto("/admin/login")
    await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
    await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
    await page.getByRole("button", { name: "Bejelentkezés" }).click()
    const forced = page.getByTestId("forced-password-change")
    await expect(forced).toBeVisible()
    // Also after a page load, at any address.
    await page.goto("/admin/labels")
    await expect(forced).toBeVisible()
    await expect(page.getByRole("table")).toHaveCount(0)

    const next = forced.locator('input[name="new_password"]')
    const repeated = forced.locator('input[name="repeated_password"]')
    const submit = forced.getByRole("button", { name: "Jelszó módosítása" })
    // The old password again is refused at its input (ADR 0061 §1).
    await forced
      .locator('input[name="current_password"]')
      .fill(SEED_ACCOUNT.password)
    await next.fill(SEED_ACCOUNT.password)
    await repeated.fill(SEED_ACCOUNT.password)
    await submit.click()
    await expect(
      forced.getByText("Az új jelszó nem lehet ugyanaz, mint a jelenlegi.")
    ).toBeVisible()
    await expect(next).toHaveAttribute("aria-invalid", "true")

    await next.fill(NEW_PASSWORD)
    await repeated.fill(NEW_PASSWORD)
    await submit.click()
    // The page that was asked for, in the same session.
    await expect(page.getByRole("table")).toBeVisible()
    await expect(page.getByText("A jelszavad megváltozott.")).toBeVisible()
    await expect(forced).toHaveCount(0)
  })
})

test.describe("changing the own account", () => {
  /** The save's endpoint. */
  const ACCOUNT = "/api/admin/account"
  /** What the test changes the account to, the same on every run. */
  const CHANGED = { name: "Minta Olga", email: "e2e-changed@example.org" }

  // A wrong current password answers 401, which Chromium logs.
  test.use({ expectedHttpErrors: [{ status: 401, path: ACCOUNT }] })

  // Gives the seed account its name and address back, as the hook above does
  // with the password. A login that answers 401 means that the address is
  // still the seed's.
  test.afterEach(async ({ playwright }) => {
    const api = await playwright.request.newContext({
      baseURL: ADMIN_ORIGIN,
      extraHTTPHeaders: { Origin: ADMIN_ORIGIN },
    })
    const { name, email, password } = SEED_ACCOUNT
    try {
      const login = await api.post("/api/admin/auth/token", {
        data: { email: CHANGED.email, password },
      })
      if (login.status() === 401) {
        return
      }
      const { token } = (await login.json()) as { token: string }
      const headers = { Authorization: `Bearer ${token}` }
      // The save states the version of the account that it replaces (ADR 0064).
      const me = await api.get(ME, { headers })
      const { version } = (await me.json()) as { version: string }
      const restored = await api.put(ACCOUNT, {
        headers,
        data: { name, email, current_password: password, version },
      })
      expect(restored.status()).toBe(200)
    } finally {
      await api.dispose()
    }
  })

  test("saves a new name and address with the current password, and signs in with the new address", async ({
    page,
  }) => {
    await signIn(page)
    const menu = page.getByRole("button", { name: "Profil" })
    // „Próba Adminisztrátor”: initials, no image (parity AUTH-08).
    await expect(menu).toHaveText("PA")
    await menu.click()
    await page.getByRole("menuitem", { name: "Fiókom" }).click()
    const form = page.getByTestId("account-page")
    const password = form.locator('input[name="current_password"]')
    const save = form.getByRole("button", { name: "Mentés" })
    await expect(form.locator('input[name="email"]')).toHaveValue(
      SEED_ACCOUNT.email
    )
    await expect(password).toHaveCount(0)

    await form.locator('input[name="name"]').fill(CHANGED.name)
    await form.locator('input[name="email"]').fill(CHANGED.email)
    await password.fill("not the password")
    await save.click()
    await expect(form.getByText("A jelenlegi jelszó hibás.")).toBeVisible()
    await expect(password).toHaveAttribute("aria-invalid", "true")
    await expect(page.getByRole("dialog")).toHaveCount(0)

    await password.fill(SEED_ACCOUNT.password)
    await save.click()
    await expect(page.getByText("A fiókod adatait elmentettük.")).toBeVisible()
    await expect(menu).toHaveText("MO")
    await expect(password).toHaveCount(0)

    // This session holds, and the next sign-in takes the new address.
    await page.goto("/admin/about")
    await expect(page.getByTestId("about-page")).toBeVisible()
    await page.goto("/admin/login")
    await page.getByLabel("E-mail-cím").fill(CHANGED.email)
    await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
    await page.getByRole("button", { name: "Bejelentkezés" }).click()
    await expect(page.getByTestId("dashboard")).toBeVisible()
  })

  test("keeps the name that is typed during a save for the next one, with the cursor where it was", async ({
    page,
  }) => {
    await signIn(page)
    await page.goto("/admin/account")
    const form = page.getByTestId("account-page")
    const name = form.locator('input[name="name"]')
    const password = form.locator('input[name="current_password"]')
    const save = form.getByRole("button", { name: "Mentés" })
    await name.fill(`${CHANGED.name} `)
    // With the address, so that the hook above gives the name back too.
    await form.locator('input[name="email"]').fill(CHANGED.email)
    await password.fill(SEED_ACCOUNT.password)

    // The server stores each save at once, and the first answer is held back
    // until the text is typed.
    const versions: unknown[] = []
    let letGo: () => void = () => undefined
    const released = new Promise<void>((resolve) => {
      letGo = resolve
    })
    await page.route(`**${ACCOUNT}`, async (route) => {
      const { version } = route.request().postDataJSON() as {
        version: unknown
      }
      versions.push(version)
      const response = await route.fetch()
      await released
      await route.fulfill({ response })
    })
    await save.click()
    await expect.poll(() => versions.length).toBe(1)
    await name.press("End")
    await page.keyboard.type("Ana")
    await page.keyboard.press("ArrowLeft")
    await expect(save).toBeDisabled()

    letGo()
    const saved = page.getByText("A fiókod adatait elmentettük.")
    await expect(saved).toBeVisible()
    // The user menu shows the stored name, the input the typed one.
    await expect(page.getByRole("button", { name: "Profil" })).toHaveText("MO")
    await expect(password).toHaveCount(0)
    await expect(name).toBeFocused()
    await page.keyboard.type("n")
    await expect(name).toHaveValue("Minta Olga Anna")

    // The next save sends it, based on the version that the first one stored.
    const next = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === ACCOUNT &&
        response.request().method() === "PUT"
    )
    await save.click()
    const answer = await next
    expect(answer.status()).toBe(200)
    expect(await answer.json()).toMatchObject({
      name: "Minta Olga Anna",
      email: CHANGED.email,
    })
    expect(versions).toHaveLength(2)
    expect(versions[1]).not.toBe(versions[0])
  })
})

test.describe("turning two-factor sign-in on and off", () => {
  /** The turn-on's endpoint. */
  const CONFIRM = "/api/admin/account/totp/confirm"
  /** The turn-off's endpoint. */
  const DISABLE = "/api/admin/account/totp/disable"
  /** The request for a new set of recovery codes. */
  const RECOVERY_CODES = "/api/admin/account/totp/recovery-codes"
  /** The sign-in's code step (ADR 0006 §4). */
  const TOTP = "/api/admin/auth/totp"

  // A wrong password of a set-up and a wrong code of a turn-off or of the
  // sign-in answer 401, which Chromium logs. Several answers, so in
  // Playwright's `[value, options]` form (session-expiry.spec.ts says why).
  test.use({
    expectedHttpErrors: [
      [
        { status: 401, path: CONFIRM },
        { status: 401, path: DISABLE },
        { status: 401, path: TOTP },
      ],
      { scope: "test" },
    ],
  })

  // Turns two-factor off for the seed account, also after a failed test,
  // and deletes its recovery codes, as a turn-off does. Every later test and
  // run signs in with the seed account through `signIn`, which types no
  // code. No admin route turns it off without a code.
  test.afterEach(async () => {
    await updateOneRow(
      `WITH codes AS (DELETE FROM user_recovery_codes WHERE user_id = (SELECT id FROM users WHERE email = '${SEED_ACCOUNT.email}')) UPDATE users SET totp_secret_encrypted = NULL, totp_enabled_at = NULL, totp_last_step = NULL WHERE email = '${SEED_ACCOUNT.email}'`
    )
  })

  test("the test's app computes the codes of RFC 6238", () => {
    // RFC 6238 Appendix B, SHA-1, with the last six of its eight digits.
    const secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
    for (const [seconds, code] of [
      [59, "287082"],
      [1_111_111_109, "081804"],
      [1_111_111_111, "050471"],
      [1_234_567_890, "005924"],
      [2_000_000_000, "279037"],
      [20_000_000_000, "353130"],
    ] as const) {
      expect(totpCode(secret, seconds * 1000)).toBe(code)
    }
    // A wrong code differs from the codes of two steps on each side.
    const now = 1_111_111_109_000
    const wrong = wrongTotpCode(secret, now)
    for (const step of [-2, -1, 0, 1, 2]) {
      expect(totpCode(secret, now + step * STEP_MS)).not.toBe(wrong)
    }
  })

  /**
   * Reads the recovery codes that „Fiókom” shows once, and hides them with
   * „Elmentettem a kódokat”.
   *
   * @param section - the two-factor section.
   * @returns the ten codes as shown, in two groups of five.
   */
  async function savedCodes(section: Locator): Promise<string[]> {
    const shown = section.getByTestId("recovery-codes").getByRole("listitem")
    await expect(shown).toHaveCount(10)
    const codes = await shown.allTextContents()
    for (const code of codes) {
      expect(code).toMatch(/^[0-9a-hjkmnp-tv-z]{5}-[0-9a-hjkmnp-tv-z]{5}$/)
    }
    expect(new Set(codes).size).toBe(10)
    await section.getByRole("button", { name: "Elmentettem a kódokat" }).click()
    await expect(section.getByTestId("recovery-codes")).toHaveCount(0)
    return codes
  }

  /**
   * Signs the seed account out through the user menu, and in again with its
   * password up to the code step.
   *
   * @param page - the signed-in page.
   */
  async function toCodeStep(page: Page) {
    await page.getByRole("button", { name: "Profil" }).click()
    await page.getByRole("menuitem", { name: "Kijelentkezés" }).click()
    await expect(page.getByTestId("sign-in-page")).toBeVisible()
    await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
    await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
    await page.getByRole("button", { name: "Bejelentkezés" }).click()
    await expect(page.getByTestId("sign-in-code-step")).toBeVisible()
  }

  /**
   * Presses a button and waits for the server's answer, however long it takes:
   * the test's own limit is the only one. The server hashes ten recovery codes
   * for a new set, and checks a typed one against all ten, which takes the
   * debug build seconds, and more than five on a loaded machine. The page
   * shows the answer at once, so what the caller expects of the page next
   * does not wait for the hashing.
   *
   * @param page - the test's page.
   * @param button - the button, whose press sends one request to `path`.
   * @param path - the path of the request.
   * @returns the answer, refused or not.
   */
  async function answerTo(
    page: Page,
    button: Locator,
    path: string
  ): Promise<Response> {
    const answer = page.waitForResponse(
      (response) => new URL(response.url()).pathname === path
    )
    await button.click()
    return answer
  }

  /**
   * Turns two-factor on for the signed-in seed account on „Fiókom”, with its
   * password and the first code (ADR 0069), and saves the first recovery
   * codes.
   *
   * @param page - the signed-in page.
   * @returns the shown key, as base32 text, and the first recovery codes.
   */
  async function turnOn(
    page: Page
  ): Promise<{ readonly secret: string; readonly codes: string[] }> {
    await page.getByRole("button", { name: "Profil" }).click()
    await page.getByRole("menuitem", { name: "Fiókom" }).click()
    const section = page.getByTestId("two-factor")
    await section.getByRole("button", { name: "Bekapcsolás" }).click()
    const secret =
      (await section.getByTestId("totp-secret").textContent()) ?? ""
    expect(secret).toMatch(/^[A-Z2-7]{32}$/)
    await section
      .locator('input[name="current_password"]')
      .fill(SEED_ACCOUNT.password)
    await section
      .locator('input[name="code"]')
      .fill(totpCode(secret, Date.now()))
    const confirm = section.getByRole("button", { name: "Megerősítés" })
    const answer = await answerTo(page, confirm, CONFIRM)
    expect(answer.status()).toBe(200)
    await expect(section).toContainText("be van kapcsolva")
    return { secret, codes: await savedCodes(section) }
  }

  test("signs in with the password and then the code, and a wrong code keeps the code step", async ({
    page,
  }) => {
    await signIn(page)
    const { secret } = await turnOn(page)
    await page.getByRole("button", { name: "Profil" }).click()
    await page.getByRole("menuitem", { name: "Kijelentkezés" }).click()
    await expect(page.getByTestId("sign-in-page")).toBeVisible()

    // The password opens no session: the code step follows, with the
    // two-factor cookie for five minutes.
    const passwordStep = page.waitForResponse(
      (response) => new URL(response.url()).pathname === "/api/admin/auth/login"
    )
    await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
    await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
    await page.getByRole("button", { name: "Bejelentkezés" }).click()
    const answered = await passwordStep
    expect(await answered.json()).toEqual({ step: "totp" })
    expect(await answered.headerValue("set-cookie")).toMatch(
      /^__Host-admin_mfa=[^;]+; HttpOnly; Secure; SameSite=Strict; Path=\/; Max-Age=300$/
    )
    await expect(
      page.getByRole("heading", { name: "Kétlépcsős azonosítás" })
    ).toBeVisible()
    const cookies = await page.context().cookies()
    expect(cookies.map((cookie) => cookie.name)).not.toContain(SESSION_COOKIE)

    // A wrong code is refused, and the step stays for the next one.
    const code = page.getByLabel("Hatjegyű kód")
    await code.fill(wrongTotpCode(secret, Date.now()))
    await page.getByRole("button", { name: "Bejelentkezés" }).click()
    await expect(page.getByRole("alert")).toContainText(
      "A kód hibás, vagy már felhasználtad."
    )
    await expect(code).toHaveValue("")

    // The turn-on used this step's code, so the app's next one signs in
    // (ADR 0006 §6, "Replay" and "Clock skew").
    const codeStep = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === TOTP && response.status() === 200
    )
    await code.fill(totpCode(secret, Date.now() + STEP_MS))
    await page.getByRole("button", { name: "Bejelentkezés" }).click()
    const signedIn = await codeStep
    expect(await signedIn.json()).toEqual({ step: "done" })
    await expect(page.getByTestId("dashboard")).toBeVisible()
    const names = (await page.context().cookies()).map((cookie) => cookie.name)
    expect(names).toContain(SESSION_COOKIE)
    expect(names).not.toContain("__Host-admin_mfa")
  })

  test("turns it on with the password and the code of the shown key, and off with the password and a later code", async ({
    page,
  }) => {
    await signIn(page)
    await page.getByRole("button", { name: "Profil" }).click()
    await page.getByRole("menuitem", { name: "Fiókom" }).click()
    const section = page.getByTestId("two-factor")
    await expect(section).toContainText("ki van kapcsolva")

    await section.getByRole("button", { name: "Bekapcsolás" }).click()
    await expect(
      section.getByRole("img", { name: "QR-kód a hitelesítő alkalmazásnak" })
    ).toBeVisible()
    // As a person copies it into an app: the groups hold no spaces.
    const secret =
      (await section.getByTestId("totp-secret").textContent()) ?? ""
    expect(secret).toMatch(/^[A-Z2-7]{32}$/)
    const password = section.locator('input[name="current_password"]')
    const code = section.locator('input[name="code"]')
    const confirm = section.getByRole("button", { name: "Megerősítés" })
    // A wrong password is refused at its input (ADR 0069), and the key
    // stays on the page: the app that has read it goes on.
    await password.fill(`${SEED_ACCOUNT.password}-rossz`)
    await code.fill(totpCode(secret, Date.now()))
    await confirm.click()
    await expect(
      section.getByText("A jelenlegi jelszó hibás.", { exact: false })
    ).toBeVisible()
    await expect(password).toHaveAttribute("aria-invalid", "true")
    await expect(page.getByRole("dialog")).toHaveCount(0)
    await expect(section.getByTestId("totp-secret")).toHaveText(secret)

    const confirmed = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === CONFIRM &&
        response.status() === 200
    )
    await password.fill(SEED_ACCOUNT.password)
    await code.fill(totpCode(secret, Date.now()))
    await confirm.click()
    // The account's other sessions ended, and this browser has a new cookie.
    expect(await (await confirmed).headerValue("set-cookie")).toMatch(
      /^__Host-admin_session=[^;]+; HttpOnly; Secure; SameSite=Strict; Path=\/; Max-Age=7200$/
    )
    await expect(
      page.getByText("Bekapcsoltad a kétlépcsős azonosítást.", { exact: false })
    ).toBeVisible()
    await expect(section).toContainText("be van kapcsolva")
    await expect(section.getByTestId("totp-secret")).toHaveCount(0)
    // The first recovery codes, shown once.
    await savedCodes(section)

    // A wrong code is refused at its input, and two-factor stays on.
    const turnOff = section.getByRole("button", { name: "Kikapcsolás" })
    await password.fill(SEED_ACCOUNT.password)
    await code.fill(wrongTotpCode(secret, Date.now()))
    await turnOff.click()
    await expect(
      section.getByText("A kód hibás, vagy már felhasználtad.", {
        exact: false,
      })
    ).toBeVisible()
    await expect(code).toHaveAttribute("aria-invalid", "true")
    await expect(page.getByRole("dialog")).toHaveCount(0)

    // The turn-on used this step's code, so the app's next one turns it off
    // (ADR 0006 §6, "Replay" and "Clock skew").
    await code.fill(totpCode(secret, Date.now() + STEP_MS))
    await turnOff.click()
    await expect(
      page.getByText("Kikapcsoltad a kétlépcsős azonosítást.", {
        exact: false,
      })
    ).toBeVisible()
    await expect(section).toContainText("ki van kapcsolva")

    // This session holds through both changes.
    await page.goto("/admin/about")
    await expect(page.getByTestId("about-page")).toBeVisible()
  })

  test("a recovery code signs in once, a new set voids the old one, and a recovery code turns it off", async ({
    page,
  }) => {
    // The server's hashing takes most of this test's time, and no step can go:
    // each of the five recovery codes that it tries costs ten Argon2id
    // verifications, whatever the code (`src/domain/recovery_codes.rs`), each
    // of the two sets ten hashes, and seven steps check the password. So each
    // of those presses waits for its answer (`answerTo`), and the test has
    // three times the time of the others: where one answer takes the server six
    // seconds, as on a busy machine, the whole test takes over 90.
    test.slow()
    await signIn(page)
    const { secret, codes } = await turnOn(page)

    // A recovery code in place of the app's code, typed as written down.
    await toCodeStep(page)
    await page
      .getByRole("button", { name: "Helyreállító kódot használok" })
      .click()
    const recovery = page.getByLabel("Helyreállító kód")
    const signInWith = page.getByRole("button", { name: "Bejelentkezés" })
    await recovery.fill(codes[0].toUpperCase())
    expect((await answerTo(page, signInWith, TOTP)).status()).toBe(200)
    await expect(page.getByTestId("dashboard")).toBeVisible()

    // The same code again is refused, and another of the set signs in.
    await toCodeStep(page)
    await page
      .getByRole("button", { name: "Helyreállító kódot használok" })
      .click()
    await recovery.fill(codes[0])
    expect((await answerTo(page, signInWith, TOTP)).status()).toBe(401)
    await expect(page.getByRole("alert")).toContainText(
      "A helyreállító kód hibás, vagy már felhasználtad."
    )
    // What was typed stays for a fix.
    await expect(recovery).toHaveValue(codes[0])
    await recovery.fill(codes[1].replace("-", ""))
    expect((await answerTo(page, signInWith, TOTP)).status()).toBe(200)
    await expect(page.getByTestId("dashboard")).toBeVisible()

    // A new set with the password and the app's code; the session holds.
    await page.getByRole("button", { name: "Profil" }).click()
    await page.getByRole("menuitem", { name: "Fiókom" }).click()
    const section = page.getByTestId("two-factor")
    await section.getByRole("button", { name: "Új helyreállító kódok" }).click()
    await section
      .locator('input[name="current_password"]')
      .fill(SEED_ACCOUNT.password)
    // The turn-on used this step's code, so the app's next one.
    await section
      .locator('input[name="code"]')
      .fill(totpCode(secret, Date.now() + STEP_MS))
    const regenerate = section.getByRole("button", { name: "Új kódok kérése" })
    const answer = await answerTo(page, regenerate, RECOVERY_CODES)
    expect(answer.status()).toBe(200)
    // No new cookie: every session holds.
    expect(await answer.headerValue("set-cookie")).toBeNull()
    await expect(
      page.getByText("Új helyreállító kódokat kaptál", { exact: false })
    ).toBeVisible()
    const fresh = await savedCodes(section)
    expect(fresh.filter((code) => codes.includes(code))).toEqual([])

    // An old code no longer turns two-factor off; a new one does.
    await section
      .getByRole("button", { name: "Helyreállító kódot használok" })
      .click()
    const password = section.locator('input[name="current_password"]')
    const turnOffWith = section.locator('input[name="recovery_code"]')
    await password.fill(SEED_ACCOUNT.password)
    await turnOffWith.fill(codes[2])
    const turnOff = section.getByRole("button", { name: "Kikapcsolás" })
    expect((await answerTo(page, turnOff, DISABLE)).status()).toBe(401)
    await expect(
      section.getByText("A helyreállító kód hibás, vagy már felhasználtad.", {
        exact: false,
      })
    ).toBeVisible()
    await expect(page.getByRole("dialog")).toHaveCount(0)
    await turnOffWith.fill(fresh[9])
    expect((await answerTo(page, turnOff, DISABLE)).status()).toBe(204)
    await expect(
      page.getByText("Kikapcsoltad a kétlépcsős azonosítást.", {
        exact: false,
      })
    ).toBeVisible()
    await expect(section).toContainText("ki van kapcsolva")
  })
})
