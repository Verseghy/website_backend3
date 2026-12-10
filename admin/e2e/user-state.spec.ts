/**
 * The deactivation of accounts in a real browser against backend3 (parity
 * NEW-10; ADR 0006 §7): the selected rows of the list deactivated together, one
 * of them activated again from its page, and one's own account, which has no
 * button and which the server refuses to deactivate.
 *
 * It needs the seed account, which it never changes. Accounts have no
 * permanent delete (their anonymisation comes with its own slice), so the two
 * that a run creates stay in the local E2E database; their names are like
 * those of `user-forms.spec.ts`, for the same reasons.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/**
 * Sends a write of the admin API with the page's session.
 *
 * @param page - the signed-in page.
 * @param path - the path below `/api/admin/users`.
 * @param data - the JSON body.
 * @returns the answer.
 */
function post(page: Page, path: string, data: object) {
  return page.request.post(`/api/admin/users${path}`, {
    data,
    // A write with the session cookie needs the admin's origin (ADR 0044).
    headers: { Origin: new URL(page.url()).origin },
  })
}

test("the selected accounts are deactivated together, and one is activated again", async ({
  page,
}) => {
  const code = randomUUID().slice(0, 8)
  const names = [`Zsófi Minta ${code}`, `Zsuzsi Minta ${code}`]
  await signIn(page)
  for (const [index, name] of names.entries()) {
    const email = `zs-${code}-${index}@example.org`
    expect((await post(page, "", { name, email })).status()).toBe(201)
  }

  const filter = encodeURIComponent(JSON.stringify({ q: code }))
  await page.goto(`/admin/users?filter=${filter}`)
  const rows = page.locator("table tbody tr")
  await expect(rows).toHaveCount(2)
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  const toolbar = page
    .locator('[data-slot="card"]')
    .filter({ hasText: "2 elem kijelölve" })
  await toolbar
    .getByRole("button", { name: "Deaktiválás", exact: true })
    .click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText(
    "Deaktiválod a kijelölt aktív fiókokat (2)?"
  )
  await dialog.getByRole("button", { name: "Deaktiválás", exact: true }).click()
  await expect(page.getByText("2 fiók deaktiválva.")).toBeVisible()
  await expect(rows.filter({ hasText: "Inaktív" })).toHaveCount(2)
  await expect(toolbar).toHaveCount(0)

  await page.getByRole("link", { name: names[0], exact: true }).click()
  await expect(page).toHaveURL(/\/admin\/users\/\d+\/show$/)
  // The list can stay on screen for a moment after the address changes, and
  // each of its rows has its own „Inaktív” badge and „Aktiválás” button, so
  // wait until the list is gone: only the list links to the other account.
  await expect(
    page.getByRole("link", { name: names[1], exact: true })
  ).toHaveCount(0)
  const activate = page.getByRole("button", { name: "Aktiválás", exact: true })
  await expect(activate).toBeVisible()
  await expect(page.getByText("Inaktív", { exact: true })).toBeVisible()
  await activate.click()
  await expect(page.getByText(`Aktiválva: „${names[0]}”.`)).toBeVisible()
  await expect(page.getByText("Aktív", { exact: true })).toBeVisible()

  // Each step is a change of the account, „Módosítás” of „Aktív”, with the
  // step's own entry beside it, newest first (research: DECISIONS R49
  // (D210)).
  await page.getByRole("link", { name: "Szerkesztés", exact: true }).click()
  await page.getByRole("button", { name: "Előzmények", exact: true }).click()
  const entries = page
    .getByRole("table", { name: "Tevékenységnapló", exact: true })
    .locator("tbody tr")
  await expect(entries.nth(0)).toContainText("Aktiválás")
  await expect(entries.nth(1)).toContainText("Módosítás")
  await expect(entries.nth(1)).toContainText("Aktív")
  await expect(entries.nth(2)).toContainText("Deaktiválás")
  await expect(entries.nth(3)).toContainText("Módosítás")
  await expect(entries.nth(3)).toContainText("Aktív")
})

test("one's own account has no button, and the server refuses it", async ({
  page,
}) => {
  await signIn(page)
  const filter = encodeURIComponent(JSON.stringify({ q: SEED_ACCOUNT.email }))
  await page.goto(`/admin/users?filter=${filter}`)
  const rows = page.locator("table tbody tr")
  await expect(rows).toHaveCount(1)
  await rows.getByRole("link").click()
  // The other button of the page has arrived by then.
  await expect(
    page.getByRole("link", { name: "Szerkesztés", exact: true })
  ).toBeVisible()
  await expect(page.getByRole("button", { name: "Deaktiválás" })).toHaveCount(0)

  const id = /\/(\d+)\/show$/.exec(new URL(page.url()).pathname)?.[1]
  // Based on the stored version, so that the guard, not ADR 0064, refuses.
  const stored = await page.request.get(`/api/admin/users/${id}`)
  const { version } = (await stored.json()) as { version: string }
  const single = await post(page, `/${id}/deactivate`, { version })
  expect(single.status()).toBe(403)
  expect(await single.json()).toMatchObject({ error: "user.own_state" })
  const bulk = await post(page, "/bulk-deactivate", { ids: [Number(id)] })
  expect(await bulk.json()).toMatchObject({
    results: [{ refusal: { error: "user.own_state" } }],
  })
})
