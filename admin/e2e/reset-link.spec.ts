/**
 * „Jelszó-visszaállító link” in a real browser against backend3 (parity
 * AUTH-05, AUTH-09; ADR 0006 §5): a link issued for a new account is shown
 * once, can be copied, and is gone once the dialog is closed; the account's
 * activity names the issue; and one's own account gets no link, also when the
 * server is asked directly.
 *
 * It needs the seed account, which it never changes. Accounts have no trash
 * yet, so the one that a run creates stays in the local E2E database, under a
 * name like those of `user-forms.spec.ts`.
 */
import { randomUUID } from "node:crypto"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"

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
