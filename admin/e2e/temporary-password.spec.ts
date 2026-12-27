/**
 * „Ideiglenes jelszó” in a real browser against backend3 (parity AUTH-05,
 * AUTH-09; ADR 0006 §4, §5, ADR 0061): a temporary password issued for a new
 * account is shown once, can be copied, and is gone once the dialog is closed;
 * the account's activity names the issue; the person signs in with it in a
 * browser of their own and must change it at once, to another password; and
 * one's own account gets none, also when the server is asked directly.
 *
 * The accounts, and the passwords that are not what a test is about, come from
 * the API: each page that a test opens takes seconds on a busy machine, and
 * `user-forms.spec.ts` tests the form that creates an account. The first test
 * compares the shown password with the server's answer, and the one with the
 * forced change signs in with such an answer, so what is shown is what works.
 *
 * It needs the seed account, which it never changes. It anonymises no
 * account (`user-anonymise.spec.ts` does), so those that a run creates stay
 * in the local E2E database, under names like those of `user-forms.spec.ts`.
 * The expiry of a temporary password is the server's clock, which the
 * request tests move (`tests/requests/admin_temporary_password.rs`).
 */
import { randomUUID } from "node:crypto"

import type { APIRequestContext } from "@playwright/test"

import { expect, expectEditPage, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { closeNotice } from "./sonner-notices.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"
/** The sign-in. */
const LOGIN_PATH = "/api/admin/auth/login"
/** The password change, the forced one included. */
const CHANGE_PATH = "/api/admin/auth/change-password"

/** The button, and the dialog that it opens. */
const TITLE = "Ideiglenes jelszó"
/** The dialog's button that issues the password. */
const ISSUE = "Jelszó kiadása"
/** What a temporary password looks like (ADR 0006 §5). */
const PASSWORD = /^[23456789ABCDEFGHJKLMNPQRSTUVWXYZ]{16}$/

/** What the server answers to an issue; the tests read the password only. */
interface Issued {
  readonly password: string
}

/** The route that issues a temporary password for an account. */
const issuePath = (id: number) => `${USERS_PATH}/${id}/temporary-password`

/**
 * Sends a write to the admin API, and expects its success.
 *
 * @param request - the requests of a signed-in browser context, or of one
 *   that signs in with this one.
 * @param origin - the admin's origin, which a write with the session cookie
 *   needs (ADR 0044).
 * @param path - the route.
 * @param data - the body, if the route reads one.
 * @returns the answer's body.
 */
async function post<Answer>(
  request: APIRequestContext,
  origin: string,
  path: string,
  data?: Readonly<Record<string, string>>
): Promise<Answer> {
  const response = await request.post(path, {
    headers: { Origin: origin },
    data,
  })
  expect(response.ok(), `${path} answered ${response.status()}`).toBe(true)
  return (await response.json()) as Answer
}

/**
 * Creates an invented account through the API.
 *
 * @param request - the requests of a signed-in browser context.
 * @param origin - as {@link post} takes it.
 * @param name - the account's name.
 * @param email - its e-mail address.
 * @returns the account's id.
 */
async function createAccount(
  request: APIRequestContext,
  origin: string,
  name: string,
  email: string
): Promise<number> {
  const account = { name, email }
  const { id } = await post<{ readonly id: number }>(
    request,
    origin,
    USERS_PATH,
    account
  )
  return id
}

test.describe("the temporary password", () => {
  test("is shown once for a new account", async ({ page }) => {
    const code = randomUUID().slice(0, 8)
    const name = `Tivadar Minta ${code}`

    await signIn(page)
    const id = await createAccount(
      page.request,
      new URL(page.url()).origin,
      name,
      `tivadar-${code}@example.org`
    )
    await page.goto(`/admin/users/${id}`)
    await expectEditPage(page, new RegExp(`/admin/users/${id}$`))

    const dialog = page.getByRole("dialog", { name: TITLE })
    const field = dialog.getByRole("textbox", { name: "Jelszó" })
    await page.getByRole("button", { name: TITLE, exact: true }).click()
    await expect(dialog).toContainText(name)
    const answer = page.waitForResponse(
      (response) => new URL(response.url()).pathname === issuePath(id)
    )
    await dialog.getByRole("button", { name: ISSUE }).click()

    await expect(field).toHaveValue(PASSWORD)
    const issued = (await (await answer).json()) as Issued
    await expect(field).toHaveValue(issued.password)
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
  })

  test("is issued again, as another one, on the account's own page", async ({
    page,
  }) => {
    const code = randomUUID().slice(0, 8)
    await signIn(page)
    const { origin } = new URL(page.url())
    const id = await createAccount(
      page.request,
      origin,
      `Tihamér Minta ${code}`,
      `tihamer-${code}@example.org`
    )
    const first = await post<Issued>(page.request, origin, issuePath(id))

    // It has the button too, and asks again.
    await page.goto(`/admin/users/${id}/show`)
    await page.getByRole("button", { name: TITLE, exact: true }).click()
    const dialog = page.getByRole("dialog", { name: TITLE })
    const field = dialog.getByRole("textbox", { name: "Jelszó" })
    const issue = dialog.getByRole("button", { name: ISSUE })
    await expect(issue).toBeVisible()
    await expect(field).toBeHidden()
    await issue.click()
    await expect(field).toHaveValue(PASSWORD)
    expect(await field.inputValue()).not.toBe(first.password)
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
      const { origin } = new URL(baseURL ?? "")
      const code = randomUUID().slice(0, 8)
      const email = `teodora-${code}@example.org`
      const own = "saját jelszó 2027"

      // The issuer signs in in a browser context of its own, so the person's
      // page has no session before the sign-in.
      const issuer = await browser.newContext({ baseURL })
      await post(issuer.request, origin, LOGIN_PATH, {
        email: SEED_ACCOUNT.email,
        password: SEED_ACCOUNT.password,
      })
      const id = await createAccount(
        issuer.request,
        origin,
        `Teodóra Minta ${code}`,
        email
      )
      const { password: temporary } = await post<Issued>(
        issuer.request,
        origin,
        issuePath(id)
      )
      await issuer.close()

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
      await closeNotice(page, "A jelszavad megváltozott.")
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
