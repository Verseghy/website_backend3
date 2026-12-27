/**
 * „Végleges törlés” of an account in a real browser against backend3: its
 * anonymisation (parity RBAC-02, NEW-05; ADR 0007 §2, ADR 0011 §6, §8). An
 * account that has acted is anonymised from the list's „Lomtár”, after a
 * question that says what stays of it; it leaves the trash and the list, its
 * address is free for a new account, and the activity log names what it did
 * „Törölt felhasználó #<id>”. Another account is anonymised from the global
 * trash, after the same question.
 *
 * It needs the seed account, an admin, which it never changes. The accounts
 * that it creates end anonymised, but for the new account with the first
 * one's address, which stays in the local E2E database, live, under a name
 * like those of `user-forms.spec.ts`. The row and the side tables are
 * checked in `tests/models/users_anonymise.rs`, the routes and their guards in
 * `tests/requests/admin_users_anonymise.rs`, and the client addresses, which
 * the E2E server does not resolve (`config/e2e.yaml`), there too.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { closeNotice, keepNotices } from "./sonner-notices.ts"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"

/** The account's own new password, invented. */
const OWN_PASSWORD = "saját jelszó 2027"

/**
 * Sends a write of the accounts' API with the page's session.
 *
 * @param page - the signed-in page.
 * @param path - the path below `/api/admin/users`.
 * @param method - the HTTP method.
 * @param data - the JSON body, if any.
 * @returns the answer.
 */
function write(
  page: Page,
  path: string,
  method: "POST" | "DELETE" = "POST",
  data?: object
) {
  return page.request.fetch(`${USERS_PATH}${path}`, {
    method,
    data,
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
  })
}

/**
 * Creates an account through the API.
 *
 * @param page - the signed-in page.
 * @param name - its name.
 * @param email - its address.
 * @returns its id.
 */
async function createAccount(
  page: Page,
  name: string,
  email: string
): Promise<number> {
  const created = await write(page, "", "POST", { name, email })
  expect(created.status()).toBe(201)
  return ((await created.json()) as { id: number }).id
}

/**
 * Moves account `id` to the trash through the API.
 *
 * @param page - the signed-in page.
 * @param id - the account.
 */
async function trash(page: Page, id: number): Promise<void> {
  expect((await write(page, `/${id}`, "DELETE")).status()).toBe(200)
}

/**
 * Answers the open question of „Végleges törlés” with yes, once it has said
 * that the account stays as „Törölt felhasználó #<id>” and that nothing
 * brings it back.
 *
 * @param page - the test's page.
 * @param id - the account's id.
 */
async function confirmAnonymisation(page: Page, id: number): Promise<void> {
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText(`„Törölt felhasználó #${id}” néven`)
  await expect(dialog).toContainText("Ezt nem lehet visszavonni.")
  await dialog
    .getByRole("button", { name: "Végleges törlés", exact: true })
    .click()
  await expect(dialog).toHaveCount(0)
}

test("an account that has acted is anonymised from the list's „Lomtár”, and the log names it by its id", async ({
  page,
  browser,
  baseURL,
}) => {
  const code = randomUUID().slice(0, 8)
  const name = `Zénó Minta ${code}`
  const email = `za-${code}@example.org`
  await signIn(page)
  const id = await createAccount(page, name, email)

  // The person acts: a temporary password, and the forced change to one of
  // their own, in a browser of their own, which writes their own entry.
  const issued = await write(page, `/${id}/temporary-password`)
  expect(issued.status()).toBe(200)
  const { password } = (await issued.json()) as { password: string }
  const context = await browser.newContext({ baseURL })
  await keepNotices(context)
  const person = await context.newPage()
  await person.goto("/admin/login")
  await person.getByLabel(/^E-mail-cím/).fill(email)
  await person.getByLabel(/^Jelszó/).fill(password)
  await person.getByRole("button", { name: "Bejelentkezés" }).click()
  const forced = person.getByTestId("forced-password-change")
  await forced.locator('input[name="current_password"]').fill(password)
  await forced.locator('input[name="new_password"]').fill(OWN_PASSWORD)
  await forced.locator('input[name="repeated_password"]').fill(OWN_PASSWORD)
  await forced.getByRole("button", { name: "Jelszó módosítása" }).click()
  await closeNotice(person, "A jelszavad megváltozott.")
  await context.close()

  await trash(page, id)
  const filter = encodeURIComponent(JSON.stringify({ q: code }))
  await page.goto(`/admin/users?filter=${filter}`)
  await page.getByRole("button", { name: "Lomtár", exact: true }).click()
  const row = page
    .locator("tbody tr")
    .filter({ has: page.getByRole("link", { name, exact: true }) })
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await row
    .getByRole("button", { name: "Végleges törlés", exact: true })
    .click()
  await expect(page.getByRole("dialog")).toContainText(
    `Végleg törlöd ezt: „${name}”?`
  )
  await confirmAnonymisation(page, id)
  await closeNotice(page, `Véglegesen törölve: „${name}”.`)
  await expect(row).toHaveCount(0)
  // Neither list shows it any more: the live one has no account of that name.
  await page.getByRole("button", { name: "Lomtár", exact: true }).click()
  await expect(page).not.toHaveURL(/trashed/)
  await expect(page.locator("tbody tr")).toHaveCount(0)

  // Its address is free for a new account.
  const again = await write(page, "", "POST", { name, email })
  expect(again.status()).toBe(201)
  expect(((await again.json()) as { id: number }).id).not.toBe(id)

  // The log keeps what the account did, under its new name, and the purge.
  const about = encodeURIComponent(
    JSON.stringify({ entity_type: "users", entity_id: String(id) })
  )
  await page.goto(`/admin/activity?filter=${about}`)
  const entries = page.locator("tbody tr")
  await expect(entries.first()).toContainText("Végleges törlés")
  await expect(entries.first()).toContainText(SEED_ACCOUNT.name)
  const own = entries.filter({ hasText: "Jelszó módosítása" })
  await expect(own).toContainText(`Törölt felhasználó #${id}`)
  await expect(page.locator("tbody").getByText(name)).toHaveCount(0)
})

test("an account is anonymised from the global trash after the same question", async ({
  page,
}) => {
  const code = randomUUID().slice(0, 8)
  const name = `Zoltán Minta ${code}`
  await signIn(page)
  const id = await createAccount(page, name, `za-${code}@example.org`)
  await trash(page, id)

  const filter = encodeURIComponent(JSON.stringify({ resource: "users", id }))
  await page.goto(`/admin/trash?filter=${filter}`)
  const trashed = page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: `#${id}`, exact: true }) })
  await expect(trashed).toContainText("Felhasználó")
  await trashed
    .getByRole("button", { name: "Végleges törlés", exact: true })
    .click()
  await confirmAnonymisation(page, id)
  await closeNotice(page, `Véglegesen törölve: „#${id}”.`)
  await expect(trashed).toHaveCount(0)

  // Not in the accounts' „Lomtár” either, and its record is gone.
  const search = encodeURIComponent(JSON.stringify({ q: code }))
  await page.goto(`/admin/users?filter=${search}`)
  await page.getByRole("button", { name: "Lomtár", exact: true }).click()
  await expect(page.locator("tbody tr")).toHaveCount(0)
  await expect(page.getByText(name)).toHaveCount(0)
  const record = await page.request.get(`${USERS_PATH}/${id}`)
  expect(record.status()).toBe(404)
})
