/**
 * „Bejelentkezési zárolás” and „Zárolás feloldása” in a real browser against
 * backend3 (parity AUTH-03; ADR 0006 §5, ADR 0023 §3): five failed sign-ins
 * lock a new account, whose page shows the lock's end and that a network's
 * lock stays; the unlock ends it, says so and names it in the account's
 * activity; and the account signs in at once with its password.
 *
 * The sign-ins go through an API context of their own, without a session, so
 * their `401` and `429` answers reach no page. The E2E configuration resolves
 * no client address (`config/e2e.yaml`), so they count on the account's
 * address only and fill no window that the suite's other sign-ins share.
 *
 * It needs the seed account, which it never changes. It anonymises no
 * account (`user-anonymise.spec.ts` does), so the one that a run creates
 * stays in the local E2E database, under a name like those of
 * `user-forms.spec.ts`.
 */
import { randomUUID } from "node:crypto"

import type { APIRequestContext, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { closeNotice } from "./sonner-notices.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"
/** The sign-in. */
const LOGIN_PATH = "/api/admin/auth/login"
/** The use of a reset link. */
const RESET_PATH = "/api/admin/auth/reset-password"
/** The invented password that the new account gets. */
const PASSWORD = "zárolás próba 2027"

/**
 * Sends a write of the admin API with the page's session.
 *
 * @param page - the signed-in page.
 * @param path - the path below `/api/admin/users`.
 * @param data - the JSON body.
 * @returns the answer.
 */
function post(page: Page, path: string, data: object) {
  return page.request.post(`${USERS_PATH}${path}`, {
    data,
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
  })
}

/**
 * Creates an account with {@link PASSWORD}, as an account manager and its
 * person would: the account, a reset link for it, and the link's use.
 *
 * @param page - the signed-in page of the seed account.
 * @param api - a context without a session, the person's.
 * @param name - the account's name.
 * @param email - the account's address.
 * @returns the account's id.
 */
async function accountWithPassword(
  page: Page,
  api: APIRequestContext,
  name: string,
  email: string
): Promise<number> {
  const created = await post(page, "", { name, email })
  expect(created.status()).toBe(201)
  const { id } = (await created.json()) as { id: number }
  const issued = await post(page, `/${id}/reset-link`, {})
  expect(issued.status()).toBe(200)
  const { link } = (await issued.json()) as { link: string }
  const token = new URL(link).hash.replace("#token=", "")
  const reset = await api.post(RESET_PATH, {
    data: { token, new_password: PASSWORD },
  })
  expect(reset.status()).toBe(204)
  return id
}

test("an account that failed sign-ins locked is unlocked and signs in at once", async ({
  page,
  playwright,
  baseURL,
}) => {
  const code = randomUUID().slice(0, 8)
  const name = `Zoltán Minta ${code}`
  const email = `zoltan-${code}@example.org`
  const api = await playwright.request.newContext({ baseURL })
  try {
    await signIn(page)
    const id = await accountWithPassword(page, api, name, email)
    const signInWith = (password: string) =>
      api.post(LOGIN_PATH, { data: { email, password } })

    // Five failures lock the address, and then the right password is refused.
    for (let attempt = 0; attempt < 5; attempt += 1) {
      expect((await signInWith("rossz jelszó")).status()).toBe(401)
    }
    expect((await signInWith(PASSWORD)).status()).toBe(429)

    await page.goto(`/admin/users/${id}/show`)
    await expect(page.getByText(/^Zárolva eddig: /)).toBeVisible()
    await expect(
      page.getByText(/továbbra sem lehet bejelentkezni/)
    ).toBeVisible()
    await page.getByRole("button", { name: "Zárolás feloldása" }).click()
    await closeNotice(page, `Zárolás feloldva: „${name}”.`)
    await expect(page.getByText("Nincs", { exact: true })).toBeVisible()
    await expect(
      page.getByRole("button", { name: "Zárolás feloldása" })
    ).toBeHidden()

    // The account's activity names the unlock.
    await page.goto(`/admin/users/${id}`)
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await expect(
      page
        .getByRole("table", { name: "Tevékenységnapló", exact: true })
        .locator("tbody tr")
        .first()
    ).toContainText("Bejelentkezési zárolás feloldása")

    // At once, with the right password.
    expect((await signInWith(PASSWORD)).status()).toBe(200)
  } finally {
    await api.dispose()
  }
})
