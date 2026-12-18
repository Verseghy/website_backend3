/**
 * The Hungarian sign-in screen in a real browser against backend3 (ADR 0006
 * §1, §4): the seed account signs in and reaches the dashboard, a protected
 * route sends a visitor without a session to the sign-in screen and back,
 * a wrong password shows the one generic message, and after five failures
 * the address has to wait (ADR 0023 §3). The session cookie is
 * checked as the browser stores it, and the account the admin reads holds
 * the seed's `admin` role with every permission (ADR 0007 §2, §7). An
 * account that signs in after another one, without a sign-out between them,
 * sees nothing of it, and starts at the dashboard. Every test also passes
 * the CSP and console guard of `fixtures.ts`; the signed-out tests list the
 * `401` answers they expect, and nothing else.
 *
 * It needs the seed account: `LOCO_ENV=e2e cargo loco db seed` after the
 * server has migrated `backend3_e2e` (the E2E CI job does both).
 */
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The cookie that carries the admin session (ADR 0006 §1). */
const SESSION_COOKIE = "__Host-admin_session"

/**
 * An answer that a test holds back.
 *
 * @returns `sent`, which resolves once the test calls `send`.
 */
function heldAnswer() {
  let send = () => {}
  const sent = new Promise<void>((resolve) => {
    send = resolve
  })
  return { sent, send: () => send() }
}

test.describe("the sign-in screen", () => {
  test("signs the seed account in and opens the dashboard", async ({
    page,
  }) => {
    const response = await page.goto("/admin/login")
    expect(response?.status()).toBe(200)
    expect(response?.headers()["content-security-policy"]).toContain(
      "default-src 'self'"
    )
    await expect(
      page.getByRole("heading", { level: 1, name: "Bejelentkezés" })
    ).toBeVisible()
    await expect(page.locator("html")).toHaveAttribute("lang", "hu")

    await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
    await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
    await page.getByRole("button", { name: "Bejelentkezés" }).click()

    await expect(page.getByTestId("dashboard")).toContainText(
      "Üdv a Verseghy-adminban!"
    )
    expect(new URL(page.url()).pathname).toBe("/admin/")

    // The cookie holds the session across a reload: checkAuth asks
    // /auth/me again and gets the account.
    await page.reload()
    await expect(page.getByTestId("dashboard")).toBeVisible()
  })

  test("reads the seed account's admin role and every permission from /auth/me", async ({
    page,
  }) => {
    // The answer the admin itself reads after the sign-in (checkAuth), as
    // the server builds it from user_roles on this request (ADR 0007 §5,
    // §7). The dashboard then opening shows that the admin accepted it.
    const me = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/admin/auth/me" &&
        response.status() === 200
    )
    await signIn(page)

    const body = (await (await me).json()) as Record<string, unknown>
    expect(body).toMatchObject({
      email: SEED_ACCOUNT.email,
      scope: "admin",
      roles: ["admin"],
      is_admin: true,
    })
    // The sixteen permissions of ADR 0007 §1, in its order.
    expect(body.permissions).toEqual([
      "edit posts",
      "publish posts",
      "edit labels",
      "edit authors",
      "edit events",
      "edit canteens",
      "edit colleagues",
      "edit users",
      "edit pages",
      "edit menu",
      "manage media",
      "view logs",
      "edit notices",
      "edit banners",
      "edit site settings",
      "edit diaktoll",
    ])
  })

  test("stores the session in a cookie that page scripts cannot read", async ({
    page,
    context,
  }) => {
    await signIn(page)

    const cookie = (await context.cookies()).find(
      (candidate) => candidate.name === SESSION_COOKIE
    )
    expect(cookie, `${SESSION_COOKIE} after the sign-in`).toBeDefined()
    expect(cookie).toMatchObject({
      httpOnly: true,
      secure: true,
      sameSite: "Strict",
      path: "/",
    })
    // A __Host- cookie has no Domain: the browser binds it to this host.
    expect(cookie?.domain).toBe("localhost")
    expect(await page.evaluate(() => document.cookie)).not.toContain(
      SESSION_COOKIE
    )
  })

  test("shows the next account nothing of one that went back here without signing out", async ({
    page,
  }) => {
    // The seed creates one account (ADR 0040 §2), so the test plays the
    // second one: it answers its sign-in, its /auth/me and its label list.
    const other = {
      pid: crypto.randomUUID(),
      name: "Másik Próbafiók",
      email: "masik@example.org",
    }
    const otherLabel = {
      id: 1,
      name: "A másik fiók címkéje",
      color: "#1E88E5",
      // Every answer of an edited record holds its version (ADR 0064).
      version: "2026-12-01T08:00:00.000001Z",
    }
    const menu = page.getByRole("button", { name: "Profil" })
    const labels = page
      .locator('[data-sidebar="content"]')
      .getByRole("link", { name: "Címkék", exact: true })
    const cell = (name: string) => page.getByRole("cell", { name, exact: true })
    const byColour = page
      .locator("table thead")
      .getByRole("button", { name: "Szín" })

    await signIn(page)
    await labels.click()
    await byColour.click()
    await expect(page).toHaveURL(/sort=color/)
    const oldLabel = await page
      .locator("tbody tr")
      .first()
      .getByRole("cell")
      .first()
      .innerText()
    while (new URL(page.url()).pathname !== "/admin/login") {
      await page.goBack()
    }

    const me = heldAnswer()
    const list = heldAnswer()
    await page.route("**/api/admin/auth/login", (route) =>
      route.fulfill({ json: { step: "done" } })
    )
    await page.route("**/api/admin/auth/me", async (route) => {
      await me.sent
      const response = await route.fetch()
      await route.fulfill({
        response,
        json: { ...(await response.json()), ...other },
      })
    })
    await page.route("**/api/admin/labels?*", async (route) => {
      await list.sent
      await route.fulfill({ json: { data: [otherLabel], total: 1 } })
    })
    const meAsked = page.waitForRequest("**/api/admin/auth/me")
    await page.getByLabel("E-mail-cím").fill(other.email)
    await page.getByLabel("Jelszó").fill("a másik fiók jelszava")
    await page.getByRole("button", { name: "Bejelentkezés" }).click()

    // Until the new account's answers arrive, nothing stands in for them.
    await meAsked
    await expect(page.getByTestId("sign-in-page")).toHaveCount(0)
    expect(await menu.count()).toBe(0)
    me.send()
    const listAsked = page.waitForRequest("**/api/admin/labels?*")
    await labels.click()
    const query = new URL((await listAsked).url()).searchParams
    expect(query.get("sort")).toBe("name")
    await expect(page).toHaveURL(/\/admin\/labels/)
    expect(await cell(oldLabel).count()).toBe(0)
    list.send()
    await expect(cell(otherLabel.name)).toBeVisible()
    await menu.click()
    await expect(page.getByRole("menu")).toContainText(other.name)
    await expect(page.getByRole("menu")).not.toContainText(SEED_ACCOUNT.name)
  })

  test("offers the source of the running build to visitors without a session", async ({
    page,
  }) => {
    await page.goto("/admin/login")
    const link = page
      .getByRole("contentinfo")
      .getByRole("link", { name: "Forráskód" })
    await expect(link).toHaveAttribute(
      "href",
      /^https:\/\/github\.com\/Verseghy\/website_backend3\/tree\/([0-9a-f]{40}|master)$/
    )
  })

  test.describe("without a session", () => {
    // checkAuth asks /auth/me, which answers 401 until the sign-in.
    test.use({
      expectedHttpErrors: [{ status: 401, path: "/api/admin/auth/me" }],
    })

    test("sends a protected route to the sign-in screen and back after the sign-in", async ({
      page,
    }) => {
      await page.goto("/admin/about")

      await expect(
        page.getByRole("heading", { level: 1, name: "Bejelentkezés" })
      ).toBeVisible()
      expect(new URL(page.url()).pathname).toBe("/admin/login")
      await expect(page.getByTestId("about-page")).toHaveCount(0)

      await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
      await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
      await page.getByRole("button", { name: "Bejelentkezés" }).click()

      await expect(page.getByTestId("about-page")).toBeVisible()
      expect(new URL(page.url()).pathname).toBe("/admin/about")
    })

    test("leads to the link's page only once: after Back without a sign-out it starts at the dashboard", async ({
      page,
    }) => {
      const signInPage = page.getByTestId("sign-in-page")
      const signInHere = async () => {
        await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
        await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
        await page.getByRole("button", { name: "Bejelentkezés" }).click()
      }
      // The browser keeps the asked page in its history over a reload.
      await page.goto("/admin/about")
      await expect(signInPage).toBeVisible()
      await page.reload()
      await signInHere()
      await expect(page.getByTestId("about-page")).toBeVisible()

      await page.goBack()
      await expect(signInPage).toBeVisible()
      expect(new URL(page.url()).pathname).toBe("/admin/login")
      await page.reload()
      await signInHere()
      await expect(page.getByTestId("dashboard")).toBeVisible()
      expect(new URL(page.url()).pathname).toBe("/admin/")
    })

    test("sends the dashboard to the sign-in screen", async ({ page }) => {
      await page.goto("/admin")
      await expect(page.getByTestId("sign-in-page")).toBeVisible()
      expect(new URL(page.url()).pathname).toBe("/admin/login")
      await expect(page.getByTestId("dashboard")).toHaveCount(0)
    })
  })

  test.describe("with a wrong password", () => {
    // The sign-in answers 401 invalid_credentials.
    test.use({
      expectedHttpErrors: [{ status: 401, path: "/api/admin/auth/login" }],
    })

    test("shows the one generic Hungarian message and sets no session", async ({
      page,
      context,
    }) => {
      await page.goto("/admin/login")
      await page.getByLabel("E-mail-cím").fill(SEED_ACCOUNT.email)
      await page.getByLabel("Jelszó").fill("egy rossz jelszó")
      await page.getByRole("button", { name: "Bejelentkezés" }).click()

      await expect(page.getByRole("alert")).toHaveText(
        "Hibás e-mail-cím vagy jelszó."
      )
      expect(new URL(page.url()).pathname).toBe("/admin/login")
      const cookies = await context.cookies()
      expect(cookies.map((cookie) => cookie.name)).not.toContain(SESSION_COOKIE)
    })

    test("answers an unknown address with the same message", async ({
      page,
    }) => {
      // A new address on every run: its failures stay counted for a day in
      // a database that is used again, and the fifth would lock it.
      const email = `senki-${crypto.randomUUID()}@example.org`
      await page.goto("/admin/login")
      await page.getByLabel("E-mail-cím").fill(email)
      await page.getByLabel("Jelszó").fill(SEED_ACCOUNT.password)
      await page.getByRole("button", { name: "Bejelentkezés" }).click()

      await expect(page.getByRole("alert")).toHaveText(
        "Hibás e-mail-cím vagy jelszó."
      )
    })
  })

  test.describe("after five failed attempts", () => {
    // Two answers, so in Playwright's `[value, options]` form
    // (session-expiry.spec.ts says why).
    test.use({
      expectedHttpErrors: [
        [
          { status: 401, path: "/api/admin/auth/login" },
          { status: 429, path: "/api/admin/auth/login" },
        ],
        { scope: "test" },
      ],
    })

    test("asks the user to wait before the next attempt", async ({ page }) => {
      // An address of this run's own, without an account: it is locked like
      // a known one, and no other test signs in with it.
      const email = `zarolt-${crypto.randomUUID()}@example.org`
      await page.goto("/admin/login")
      await page.getByLabel("E-mail-cím").fill(email)
      await page.getByLabel("Jelszó").fill("egy rossz jelszó")
      const attempt = async () => {
        const answer = page.waitForResponse("**/api/admin/auth/login")
        await page.getByRole("button", { name: "Bejelentkezés" }).click()
        return answer
      }

      for (let failure = 1; failure <= 5; failure += 1) {
        expect((await attempt()).status(), `failure ${failure}`).toBe(401)
        await expect(page.getByRole("alert")).toHaveText(
          "Hibás e-mail-cím vagy jelszó."
        )
      }
      const locked = await attempt()
      expect(locked.status()).toBe(429)
      expect(Number(locked.headers()["retry-after"])).toBeGreaterThan(0)
      await expect(page.getByRole("alert")).toHaveText(
        "Túl sok sikertelen próbálkozás. Próbáld újra később!"
      )
    })
  })
})
