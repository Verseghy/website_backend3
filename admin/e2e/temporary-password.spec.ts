/**
 * „Ideiglenes jelszó” in a real browser against backend3 (parity AUTH-05,
 * AUTH-09; ADR 0006 §4, §5, ADR 0061): a temporary password issued for a new
 * account is shown once, can be copied, and is gone once the dialog is closed;
 * the account's activity names the issue; the person signs in with it in a
 * browser of their own and must change it at once, to another password; and
 * one's own account gets none, also when the server is asked directly.
 *
 * It needs the seed account, which it never changes. Accounts have no
 * permanent delete (their anonymisation comes with its own slice), so those
 * that a run creates stay in the local E2E database, under names like those of
 * `user-forms.spec.ts`. The expiry of a temporary password is the server's
 * clock, which the request tests move
 * (`tests/requests/admin_temporary_password.rs`).
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"
/** The password change, the forced one included. */
const CHANGE_PATH = "/api/admin/auth/change-password"

/** The button, and the dialog that it opens. */
const TITLE = "Ideiglenes jelszó"
/** The dialog's button that issues the password. */
const ISSUE = "Jelszó kiadása"
/** What a temporary password looks like (ADR 0006 §5). */
const PASSWORD = /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{16}$/

/**
 * Creates an invented account through the admin and leaves `page` on its edit
 * page.
 *
 * @param page - a signed-in page.
 * @param name - the account's name.
 * @param email - its e-mail address.
 */
async function createAccount(page: Page, name: string, email: string) {
  await page.goto("/admin/users/create")
  await page.getByRole("textbox", { name: /^Név/ }).fill(name)
  await page.getByRole("textbox", { name: /^E-mail-cím/ }).fill(email)
  // Leads to the edit page, where the credential is issued next.
  await page.getByRole("button", { name: "Mentés és szerkesztés" }).click()
  await expect(page).toHaveURL(/\/admin\/users\/\d+$/)
}

test.describe("the temporary password", () => {
  test("is shown once for a new account", async ({ page }) => {
    const code = randomUUID().slice(0, 8)
    const name = `Tivadar Minta ${code}`

    await signIn(page)
    await createAccount(page, name, `tivadar-${code}@example.org`)

    const button = page.getByRole("button", { name: TITLE, exact: true })
    const dialog = page.getByRole("dialog", { name: TITLE })
    const field = dialog.getByRole("textbox", { name: "Jelszó" })
    await button.click()
    await expect(dialog).toContainText(name)
    await dialog.getByRole("button", { name: ISSUE }).click()

    await expect(field).toHaveValue(PASSWORD)
    await expect(dialog).toContainText("Eddig lehet vele bejelentkezni: ")
    const first = await field.inputValue()
    // A click beside the dialog does not lose the password.
    await page.mouse.click(2, 2)
    await expect(field).toHaveValue(first)

    await page.context().grantPermissions(["clipboard-read", "clipboard-write"])
    await dialog.getByRole("button", { name: "Másolás" }).click()
    await expect(dialog.getByRole("status")).toHaveText(
      "A jelszó a vágólapon van."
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
    ).toContainText("Ideiglenes jelszó kiadása")

    // The account's own page has the button too, and asks again.
    await page.goto(`${page.url()}/show`)
    await button.click()
    await expect(field).toBeHidden()
    await dialog.getByRole("button", { name: ISSUE }).click()
    await expect(field).toHaveValue(PASSWORD)
    expect(await field.inputValue()).not.toBe(first)
  })

  test.describe("in the browser of the person who got it", () => {
    // The temporary password again as the new one answers 422. Two answers
    // or more go in a tuple of their own: Playwright reads a bare array of
    // two as a value with its options.
    test.use({
      expectedHttpErrors: [
        [
          { status: 401, path: "/api/admin/auth/me" },
          { status: 422, path: CHANGE_PATH },
        ],
        { scope: "test" },
      ],
    })

    test("signs in only to the forced change, which takes another password", async ({
      page,
      browser,
      baseURL,
    }) => {
      const code = randomUUID().slice(0, 8)
      const email = `teodora-${code}@example.org`
      const own = "saját jelszó 2027"

      // The issuer signs in in a browser context of its own, so the person's
      // page has no session before the sign-in.
      const issuerContext = await browser.newContext({ baseURL })
      const issuer = await issuerContext.newPage()
      await signIn(issuer)
      await createAccount(issuer, `Teodóra Minta ${code}`, email)
      await issuer.getByRole("button", { name: TITLE, exact: true }).click()
      const dialog = issuer.getByRole("dialog", { name: TITLE })
      await dialog.getByRole("button", { name: ISSUE }).click()
      const field = dialog.getByRole("textbox", { name: "Jelszó" })
      await expect(field).toHaveValue(PASSWORD)
      const temporary = await field.inputValue()
      await issuerContext.close()

      await page.goto("/admin/login")
      await page.getByLabel(/^E-mail-cím/).fill(email)
      await page.getByLabel(/^Jelszó/).fill(temporary)
      await page.getByRole("button", { name: "Bejelentkezés" }).click()
      const forced = page.getByTestId("forced-password-change")
      await expect(forced).toBeVisible()
      // Also at any other address. A new account holds no permission, so the
      // page asked for is one that every account may open.
      await page.goto("/admin/about")
      await expect(forced).toBeVisible()

      const next = forced.locator('input[name="new_password"]')
      const repeated = forced.locator('input[name="repeated_password"]')
      const submit = forced.getByRole("button", { name: "Jelszó módosítása" })
      await forced.locator('input[name="current_password"]').fill(temporary)
      // The temporary password itself is no new password (ADR 0061 §1).
      await next.fill(temporary)
      await repeated.fill(temporary)
      await submit.click()
      await expect(
        forced.getByText("Az új jelszó nem lehet ugyanaz, mint a jelenlegi.")
      ).toBeVisible()
      await expect(next).toHaveAttribute("aria-invalid", "true")

      await next.fill(own)
      await repeated.fill(own)
      await submit.click()
      // The page that was asked for, in the same session.
      await expect(page.getByText("A jelszavad megváltozott.")).toBeVisible()
      await expect(forced).toHaveCount(0)
      await expect(page.getByTestId("about-page")).toBeVisible()
      await expect(page.getByRole("button", { name: "Profil" })).toBeVisible()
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
    const answer = await page.request.post(
      `${USERS_PATH}/${id}/temporary-password`,
      // A write with the session cookie needs the admin's origin (ADR 0044).
      { headers: { Origin: new URL(page.url()).origin } }
    )
    expect(answer.status()).toBe(403)
    expect(await answer.json()).toMatchObject({ error: "user.own_credential" })
  })
})
