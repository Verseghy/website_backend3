/**
 * „Kétlépcsős azonosítás alaphelyzetbe állítása” in a real browser against
 * backend3 (parity NEW-09; ADR 0006 §6, "Lost device and lost codes"): a person
 * sets a password with a reset link and turns two-factor sign-in on; the
 * account manager sees it on the account's page and resets it after a
 * question; the person's session ends, the person signs in with the password
 * alone, and the account's activity names the reset with the manager as its
 * actor. The server
 * refuses a reset of one's own two-factor sign-in.
 *
 * The manager is the seed account, which it never changes: its two-factor
 * sign-in stays off, because every other admin test signs in with it without a
 * code. That is also why the own account's page cannot show here that it
 * offers no reset; `TwoFactorReset.test.tsx` shows it. The person is a new
 * account in a browser context of its own. Accounts have no permanent delete
 * (their anonymisation comes with its own slice), so the one that a run
 * creates stays in the local E2E database, under a name like those of
 * `user-forms.spec.ts`.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { totpCode } from "./totp.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"

/** The button, and the confirming one of its question. */
const RESET = "Kétlépcsős azonosítás alaphelyzetbe állítása"

/**
 * The reset's entry in the account's activity (`activity.action.totp_reset`):
 * the same words as the button.
 */
const ENTRY = "Kétlépcsős azonosítás alaphelyzetbe állítása"

/**
 * Signs `person` in with `email` and `password` on the sign-in page, and waits
 * for the dashboard: there is no code step.
 *
 * @param person - the person's page, in a context without a session.
 * @param email - the account's address.
 * @param password - its password.
 */
async function signInAs(person: Page, email: string, password: string) {
  await person.goto("/admin/login")
  await person.getByLabel("E-mail-cím").fill(email)
  await person.getByLabel("Jelszó").fill(password)
  await person.getByRole("button", { name: "Bejelentkezés" }).click()
  await expect(person.getByTestId("dashboard")).toBeVisible()
}

/**
 * Turns two-factor on for the signed-in person on „Fiókom”, with the password
 * and the current code of the shown key, and hides the recovery codes, which
 * the reset deletes unused.
 *
 * @param person - the person's signed-in page.
 * @param password - the person's password.
 */
async function turnOn(person: Page, password: string) {
  await person.getByRole("button", { name: "Profil" }).click()
  await person.getByRole("menuitem", { name: "Fiókom" }).click()
  const section = person.getByTestId("two-factor")
  await section.getByRole("button", { name: "Bekapcsolás" }).click()
  const secret = (await section.getByTestId("totp-secret").textContent()) ?? ""
  expect(secret).toMatch(/^[A-Z2-7]{32}$/)
  await section.locator('input[name="current_password"]').fill(password)
  await section.locator('input[name="code"]').fill(totpCode(secret, Date.now()))
  await section.getByRole("button", { name: "Megerősítés" }).click()
  await expect(section).toContainText("be van kapcsolva")
  await expect(section.getByTestId("recovery-codes")).toBeVisible()
  await section.getByRole("button", { name: "Elmentettem a kódokat" }).click()
}

test.describe("the reset of two-factor sign-in", () => {
  test("is offered while it is on, asks first, ends the person's sessions and lets the password alone sign in", async ({
    page,
    browser,
    baseURL,
  }) => {
    // Two browser contexts, a reset link, a two-factor set-up, the reset and
    // a fresh sign-in: about two thirds of the 30-second default on a slow
    // machine, so a loaded runner gets three times that.
    test.slow()
    const code = randomUUID().slice(0, 8)
    const name = `Tímea Minta ${code}`
    const email = `timea-${code}@example.org`
    const password = "új jelszó 2027"
    const origin = { Origin: new URL(baseURL ?? "").origin }

    // The manager creates the account and issues its reset link, whose
    // screen `reset-link.spec.ts` drives.
    await signIn(page)
    const created = await page.request.post(USERS_PATH, {
      data: { name, email },
      // A write with the session cookie needs the admin's origin (ADR 0044).
      headers: origin,
    })
    expect(created.status()).toBe(201)
    const { id } = (await created.json()) as { id: number }
    const issued = await page.request.post(`${USERS_PATH}/${id}/reset-link`, {
      headers: origin,
    })
    expect(issued.status()).toBe(200)
    const { link } = (await issued.json()) as { link: string }

    // Two-factor is off: the page says so and offers no reset.
    await page.goto(`/admin/users/${id}/show`)
    const button = page.getByRole("button", { name: RESET, exact: true })
    await expect(page.getByText("Kikapcsolva", { exact: true })).toBeVisible()
    await expect(button).toHaveCount(0)

    // The person sets the password and turns two-factor on, in a browser of
    // their own, which is closed whatever happens, so that a failed
    // assertion leaves no browser behind.
    const personContext = await browser.newContext({ baseURL })
    try {
      const person = await personContext.newPage()
      await person.goto(link)
      await person
        .getByRole("textbox", { name: "Új jelszó", exact: true })
        .fill(password)
      await person
        .getByRole("textbox", { name: "Új jelszó még egyszer" })
        .fill(password)
      await person.getByRole("button", { name: "Új jelszó beállítása" }).click()
      await expect(person.getByRole("status")).toHaveText(
        "Az új jelszavad érvényes. Most már bejelentkezhetsz vele."
      )
      await signInAs(person, email, password)
      await turnOn(person, password)
      const me = "/api/admin/auth/me"
      expect((await person.request.get(me)).status()).toBe(200)

      // The manager sees it on, and resets it after the question.
      await page.reload()
      await expect(page.getByText("Bekapcsolva", { exact: true })).toBeVisible()
      await button.click()
      const question = page.getByRole("dialog")
      await expect(question).toContainText(
        `Alaphelyzetbe állítod ennek a fióknak a kétlépcsős azonosítását: „${name}”?`
      )
      await expect(question).toContainText("minden eszközön kijelentkeztetjük")
      await question.getByRole("button", { name: RESET, exact: true }).click()
      await expect(
        page.getByText(
          `Kétlépcsős azonosítás alaphelyzetbe állítva: „${name}”.`
        )
      ).toBeVisible()
      await expect(page.getByText("Kikapcsolva", { exact: true })).toBeVisible()
      await expect(button).toHaveCount(0)

      // The person's session has ended (ADR 0006 §2), and the password alone
      // signs in again, without a code step.
      expect((await person.request.get(me)).status()).toBe(401)
      await signInAs(person, email, password)
    } finally {
      await personContext.close()
    }

    // The account's activity names the reset once, with the manager as its
    // actor; the person's sign-in after it is newer.
    await page.getByRole("link", { name: "Szerkesztés", exact: true }).click()
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    const reset = page
      .getByRole("table", { name: "Tevékenységnapló", exact: true })
      .locator("tbody tr")
      .filter({ hasText: ENTRY })
    await expect(reset).toHaveCount(1)
    await expect(reset).toContainText(SEED_ACCOUNT.name)
  })

  test("is refused for one's own account", async ({ page }) => {
    await signIn(page)
    const filter = encodeURIComponent(JSON.stringify({ q: SEED_ACCOUNT.email }))
    await page.goto(`/admin/users?filter=${filter}`)
    await page
      .getByRole("link", { name: SEED_ACCOUNT.name, exact: true })
      .click()
    await expect(page).toHaveURL(/\/admin\/users\/\d+\/show$/)

    const id = /\/(\d+)\/show$/.exec(new URL(page.url()).pathname)?.[1]
    const answer = await page.request.post(`${USERS_PATH}/${id}/totp-reset`, {
      // A write with the session cookie needs the admin's origin (ADR 0044).
      headers: { Origin: new URL(page.url()).origin },
    })
    expect(answer.status()).toBe(403)
    expect(await answer.json()).toMatchObject({ error: "user.own_totp_reset" })
  })
})
