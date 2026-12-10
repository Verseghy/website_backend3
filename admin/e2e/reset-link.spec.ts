/**
 * „Jelszó-visszaállító link” in a real browser against backend3 (parity
 * AUTH-05, AUTH-09; ADR 0006 §5): a link issued for a new account is shown
 * once, can be copied, and is gone once the dialog is closed; the account's
 * activity names the issue; the link sets a password once, in a browser
 * without a session, and the account signs in with it; and one's own account
 * gets no link, also when the server is asked directly.
 *
 * It needs the seed account, which it never changes. Accounts have no
 * permanent delete (their anonymisation comes with its own slice), so the one
 * that a run creates stays in the local E2E database, under a name like those
 * of `user-forms.spec.ts`.
 */
import { randomUUID } from "node:crypto"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"
/** The use of a link. */
const RESET_PATH = "/api/admin/auth/reset-password"

/** The button, and the dialog that it opens. */
const TITLE = "Jelszó-visszaállító link"

test.describe("the reset link", () => {
  test("is shown once for a new account", async ({ page }) => {
    const code = randomUUID().slice(0, 8)
    const name = `Zsolt Minta ${code}`

    await signIn(page)
    await page.goto("/admin/users/create")
    await page.getByRole("textbox", { name: /^Név/ }).fill(name)
    await page
      .getByRole("textbox", { name: /^E-mail-cím/ })
      .fill(`zsolt-${code}@example.org`)
    // Leads to the edit page, where the credential is issued next.
    await page.getByRole("button", { name: "Mentés és szerkesztés" }).click()
    await expect(page).toHaveURL(/\/admin\/users\/\d+$/)

    const button = page.getByRole("button", { name: TITLE, exact: true })
    const dialog = page.getByRole("dialog", { name: TITLE })
    const field = dialog.getByRole("textbox", { name: "Link" })
    await button.click()
    await expect(dialog).toContainText(name)
    await dialog.getByRole("button", { name: "Link kiadása" }).click()

    // The E2E configuration's admin origin is the server's own.
    const origin = new URL(page.url()).origin.replaceAll(".", "\\.")
    const link = new RegExp(
      `^${origin}/admin/jelszo-visszaallitas#token=[A-Za-z0-9_-]{43}$`
    )
    await expect(field).toHaveValue(link)
    await expect(dialog).toContainText("Eddig használható: ")
    const first = await field.inputValue()
    // A click beside the dialog does not lose the link.
    await page.mouse.click(2, 2)
    await expect(field).toHaveValue(first)

    await page.context().grantPermissions(["clipboard-read", "clipboard-write"])
    await dialog.getByRole("button", { name: "Másolás" }).click()
    await expect(dialog.getByRole("status")).toHaveText(
      "A link a vágólapon van."
    )
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
      first
    )

    await dialog.getByRole("button", { name: "Bezárás" }).last().click()
    await expect(dialog).toBeHidden()
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await expect(
      page
        .getByRole("table", { name: "Tevékenységnapló", exact: true })
        .locator("tbody tr")
        .first()
    ).toContainText("Új jelszó beállítására szolgáló link kiadása")

    // The account's own page has the button too, and asks again.
    await page.goto(`${page.url()}/show`)
    await button.click()
    await expect(field).toBeHidden()
    await dialog.getByRole("button", { name: "Link kiadása" }).click()
    await expect(field).toHaveValue(link)
    expect(await field.inputValue()).not.toBe(first)
  })

  test.describe("in the browser of the person who got it", () => {
    // Nobody is signed in there, and the link works once. Two answers or
    // more go in a tuple of their own: Playwright reads a bare array of two
    // as a value with its options.
    test.use({
      expectedHttpErrors: [
        [
          { status: 401, path: "/api/admin/auth/me" },
          { status: 422, path: RESET_PATH },
        ],
        { scope: "test" },
      ],
    })

    test("is issued in the admin and sets a password once, without a session", async ({
      page,
      browser,
      baseURL,
    }) => {
      const code = randomUUID().slice(0, 8)
      const email = `jolan-${code}@example.org`
      const password = "új jelszó 2027"

      // The issuer signs in in a browser context of its own, so the person's
      // page has no session before the sign-in.
      const issuerContext = await browser.newContext({ baseURL })
      const issuer = await issuerContext.newPage()
      await signIn(issuer)
      await issuer.goto("/admin/users/create")
      await issuer
        .getByRole("textbox", { name: /^Név/ })
        .fill(`Jolán Minta ${code}`)
      await issuer.getByRole("textbox", { name: /^E-mail-cím/ }).fill(email)
      await issuer
        .getByRole("button", { name: "Mentés és szerkesztés" })
        .click()
      await expect(issuer).toHaveURL(/\/admin\/users\/\d+$/)
      await issuer.getByRole("button", { name: TITLE, exact: true }).click()
      const dialog = issuer.getByRole("dialog", { name: TITLE })
      await dialog.getByRole("button", { name: "Link kiadása" }).click()
      const field = dialog.getByRole("textbox", { name: "Link" })
      await expect(field).toHaveValue(/#token=/)
      const link = await field.inputValue()
      await issuerContext.close()

      // The token is in the body of one request and in no address that the
      // browser sends: Playwright reports a navigation with its fragment.
      const token = new URL(link).hash.replace("#token=", "")
      const addresses: string[] = []
      page.on("request", (request) => {
        const sent = new URL(request.url())
        sent.hash = ""
        addresses.push(sent.href)
      })

      const submit = async () => {
        await page
          .getByRole("textbox", { name: "Új jelszó", exact: true })
          .fill(password)
        await page
          .getByRole("textbox", { name: "Új jelszó még egyszer" })
          .fill(password)
        await page.getByRole("button", { name: "Új jelszó beállítása" }).click()
      }
      await page.goto(link)
      await expect(
        page.getByRole("heading", { name: "Jelszó visszaállítása" })
      ).toBeVisible()
      await submit()
      await expect(page.getByRole("status")).toHaveText(
        "Az új jelszavad érvényes. Most már bejelentkezhetsz vele."
      )

      await page.reload()
      await submit()
      await expect(page.getByRole("alert")).toContainText(
        "Ez a link érvénytelen vagy lejárt."
      )

      await page.goto("/admin/login")
      await page.getByLabel(/^E-mail-cím/).fill(email)
      await page.getByLabel(/^Jelszó/).fill(password)
      await page.getByRole("button", { name: "Bejelentkezés" }).click()
      await expect(page.getByRole("button", { name: "Profil" })).toBeVisible()
      expect(addresses.filter((url) => url.includes(token))).toEqual([])
    })
  })

  test("is not offered for one's own account, and the server refuses it", async ({
    page,
  }) => {
    await signIn(page)
    const filter = encodeURIComponent(JSON.stringify({ q: SEED_ACCOUNT.email }))
    await page.goto(`/admin/users?filter=${filter}`)
    await page
      .getByRole("link", { name: SEED_ACCOUNT.name, exact: true })
      .click()
    await expect(
      page.getByRole("link", { name: "Szerkesztés", exact: true })
    ).toBeVisible()
    await expect(
      page.getByRole("button", { name: TITLE, exact: true })
    ).toBeHidden()

    const id = /\/(\d+)\/show$/.exec(new URL(page.url()).pathname)?.[1]
    const answer = await page.request.post(`${USERS_PATH}/${id}/reset-link`, {
      // A write with the session cookie needs the admin's origin (ADR 0044).
      headers: { Origin: new URL(page.url()).origin },
    })
    expect(answer.status()).toBe(403)
    expect(await answer.json()).toMatchObject({ error: "user.own_credential" })
  })
})
