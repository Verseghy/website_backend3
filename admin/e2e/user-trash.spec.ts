/**
 * The accounts' trash in a real browser against backend3 (parity RBAC-02,
 * NEW-05; ADR 0006 §7, ADR 0011 §3, §8, ADR 0056): a deactivated account
 * deleted from its page and from the list, brought back with „Visszavonás”,
 * from the list's „Lomtár” and from the global trash, each time as deactivated
 * as it was, both of which offer the admin „Végleges törlés”, the
 * anonymisation, which `user-anonymise.spec.ts` takes; the selected rows
 * deleted together and brought back; the same steps as an account that may
 * edit users but holds no admin role, which is offered no „Törlés” of an
 * admin's account (ADR 0007 §6); and one's own account, which has no
 * „Törlés” and which the server refuses to delete. What every resource's
 * trash shares is tested with the labels (`label-trash.spec.ts`); that a
 * delete ends the account's sessions, with the server's other guards, in
 * `tests/requests/admin_users_trash.rs`.
 *
 * It needs the seed account, which it never changes. The E2E database has no
 * second account (ADR 0040), so the test of the account without the admin
 * role takes the role out of the seed account's `/auth/me`, from which the
 * admin UI decides what to offer; what the server refuses such an account is
 * in the request tests. The four accounts that a run creates stay in the
 * local E2E database, live; their names are like those of
 * `user-forms.spec.ts`, for the same reasons.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/**
 * Sends a write of the admin API with the page's session.
 *
 * @param page - the signed-in page.
 * @param method - the HTTP method.
 * @param path - the path below `/api/admin/users`.
 * @param data - the JSON body, if any.
 * @returns the answer.
 */
function write(
  page: Page,
  method: "POST" | "DELETE",
  path: string,
  data?: object
) {
  return page.request.fetch(`/api/admin/users${path}`, {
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
 * @returns its id, and the version that the create answered, which a state
 *   step of the account states (ADR 0064).
 */
async function createAccount(
  page: Page,
  name: string,
  email: string
): Promise<{ id: number; version: string }> {
  const created = await write(page, "POST", "", { name, email })
  expect(created.status()).toBe(201)
  const { id, version } = (await created.json()) as {
    id: number
    version: string
  }
  return { id, version }
}

/** The button of that exact name. */
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true })

/**
 * An account's row of the list on screen.
 *
 * @param page - the test's page.
 * @param name - the account's name.
 * @returns the row.
 */
const rowOf = (page: Page, name: string) =>
  page
    .locator("tbody tr")
    .filter({ has: page.getByRole("link", { name, exact: true }) })

/**
 * Opens the list of the live accounts, searched for a term.
 *
 * @param page - the test's page.
 * @param q - the term.
 */
async function openList(page: Page, q: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q }))
  await page.goto(`/admin/users?filter=${filter}`)
}

/**
 * Answers the open question of „Törlés” with yes, once it has said that the
 * accounts' sessions end.
 *
 * @param page - the test's page.
 */
async function confirmDelete(page: Page): Promise<void> {
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("minden eszközön kijelentkeztetjük")
  await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(dialog).toHaveCount(0)
}

/**
 * Expects the one notification of a restore, then closes it and waits until
 * it is gone.
 *
 * A notification without a button goes by itself only after sonner's 4
 * seconds, and the test brings the same account back again sooner than that:
 * left open, this one would still be on screen beside the next restore's, of
 * the same text. Closed, each step finds its own notification and only that
 * one, and a restore that showed two would still fail the check.
 *
 * @param page - the test's page.
 * @param name - the name that the notification gives the account.
 */
async function expectRestoredNotice(page: Page, name: string): Promise<void> {
  const notice = page
    .locator("[data-sonner-toast]")
    .filter({ hasText: `Visszaállítva: „${name}”.` })
  await expect(notice).toBeVisible()
  await notice.getByRole("button", { name: "Bezárás", exact: true }).click()
  await expect(notice).toHaveCount(0)
}

test("a deactivated account is deleted and brought back three ways, deactivated as it was", async ({
  page,
}) => {
  const code = randomUUID().slice(0, 8)
  const name = `Zsanett Minta ${code}`
  await signIn(page)
  const { id, version } = await createAccount(
    page,
    name,
    `zt-${code}@example.org`
  )
  // A state step states the version that it is based on (ADR 0064).
  const deactivated = await write(page, "POST", `/${id}/deactivate`, {
    version,
  })
  expect(deactivated.status()).toBe(200)

  // From its page, and back with the notice's „Visszavonás”. The delete leads
  // to the list, which is still searched.
  const row = rowOf(page, name)
  await openList(page, code)
  await row.getByRole("link", { name, exact: true }).click()
  await expect(page).toHaveURL(new RegExp(`/admin/users/${id}/show$`))
  await expect(page.getByText("Inaktív", { exact: true })).toBeVisible()
  await button(page, "Törlés").click()
  await confirmDelete(page)
  await expect(page.getByText(`A lomtárba került: „${name}”.`)).toBeVisible()
  await expect(page).toHaveURL(/\/admin\/users(\?|$)/)
  await button(page, "Visszavonás").click()
  await expectRestoredNotice(page, name)
  await expect(row).toContainText("Inaktív")

  // From the list, and back from its „Lomtár”, which names who deleted it and
  // offers the admin the permanent delete, the anonymisation, beside the
  // restore.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText("Lomtárban")
  await expect(row).toContainText(SEED_ACCOUNT.name)
  await expect(
    row.getByRole("button", { name: "Végleges törlés" })
  ).toBeVisible()
  await row.getByRole("button", { name: "Visszaállítás", exact: true }).click()
  await expectRestoredNotice(page, name)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText("Inaktív")

  // From the global trash, where an account is named by its id only, as the
  // activity log names people (ADR 0011 §5).
  expect((await write(page, "DELETE", `/${id}`)).status()).toBe(200)
  const filter = encodeURIComponent(JSON.stringify({ resource: "users", id }))
  await page.goto(`/admin/trash?filter=${filter}`)
  const trashed = page
    .locator("tbody tr")
    .filter({ has: page.getByRole("cell", { name: `#${id}`, exact: true }) })
  await expect(trashed).toContainText("Felhasználó")
  await expect(
    trashed.getByRole("button", { name: "Végleges törlés" })
  ).toBeVisible()
  await trashed.getByRole("button", { name: "Visszaállítás" }).click()
  await expectRestoredNotice(page, `#${id}`)
  await expect(trashed).toHaveCount(0)
  // Back in the list of the live accounts, as deactivated as it was.
  await openList(page, code)
  await expect(row).toContainText("Inaktív")

  // Each step has its entry, newest first, and none of them changed the
  // account's fields.
  await page.goto(`/admin/users/${id}`)
  await button(page, "Előzmények").click()
  const entries = page
    .getByRole("table", { name: "Tevékenységnapló", exact: true })
    .locator("tbody tr")
  for (const [index, action] of [
    "Visszaállítás a lomtárból",
    "Lomtárba helyezés",
    "Visszaállítás a lomtárból",
    "Lomtárba helyezés",
    "Visszaállítás a lomtárból",
    "Lomtárba helyezés",
    "Deaktiválás",
  ].entries()) {
    await expect(entries.nth(index)).toContainText(action)
  }
  await expect(page.getByRole("textbox", { name: /^Név/ })).toHaveValue(name)
})

test("the selected accounts are deleted together, and brought back together", async ({
  page,
}) => {
  const code = randomUUID().slice(0, 8)
  const names = [`Zsófi Minta ${code}`, `Zsuzsi Minta ${code}`]
  await signIn(page)
  for (const [index, name] of names.entries()) {
    await createAccount(page, name, `zt-${code}-${index}@example.org`)
  }

  await openList(page, code)
  const rows = page.locator("table tbody tr")
  await expect(rows).toHaveCount(2)
  await page.getByRole("checkbox", { name: "Összes kijelölése" }).click()
  const toolbar = page
    .locator('[data-slot="card"]')
    .filter({ hasText: "2 elem kijelölve" })
  // „Deaktiválás” of the selected rows stays beside „Törlés”.
  await expect(
    toolbar.getByRole("button", { name: "Deaktiválás", exact: true })
  ).toBeVisible()
  await toolbar.getByRole("button", { name: "Törlés", exact: true }).click()
  await expect(page.getByRole("dialog")).toContainText(
    "Törlöd a kijelölt elemeket (2)?"
  )
  await confirmDelete(page)
  await expect(page.getByText("2 elem a lomtárba került.")).toBeVisible()
  await expect(rows).toHaveCount(0)
  await button(page, "Visszavonás").click()
  await expect(page.getByText("2 elem visszaállítva.")).toBeVisible()
  await expect(rows.filter({ hasText: "Aktív" })).toHaveCount(2)
})

/**
 * Makes the admin UI take the seed account for another account that holds
 * every permission, `edit users` among them, but not the admin role
 * (ADR 0007 §2): another address, since the admin UI tells one's own account
 * by its address, no role, and no „Végleges törlés”, which only the admin
 * role gives.
 *
 * @param page - the test's page, before the sign-in.
 */
async function playUserEditor(page: Page): Promise<void> {
  await page.route("**/api/admin/auth/me", async (route) => {
    const response = await route.fetch()
    const me = await response.json()
    expect(me.access.users).toEqual(
      expect.arrayContaining(["delete", "restore"])
    )
    const access = Object.fromEntries(
      Object.entries(me.access as Record<string, string[]>).map(
        ([resource, actions]) => [
          resource,
          actions.filter((action) => action !== "purge"),
        ]
      )
    )
    await route.fulfill({
      response,
      json: {
        ...me,
        email: "felhasznalo-kezelo@example.org",
        roles: [],
        is_admin: false,
        access,
      },
    })
  })
}

test("an account without the admin role deletes, undoes and restores, but not an admin's account", async ({
  page,
}) => {
  const code = randomUUID().slice(0, 8)
  const name = `Zsóka Minta ${code}`
  await playUserEditor(page)
  await signIn(page)
  await createAccount(page, name, `zt-${code}@example.org`)

  // From the list, and back with the notice's „Visszavonás”.
  const row = rowOf(page, name)
  await openList(page, code)
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Visszavonás").click()
  await expect(page.getByText(`Visszaállítva: „${name}”.`)).toBeVisible()
  await expect(row).toContainText("Aktív")

  // Again, and back from „Lomtár”, whose only button is „Visszaállítás”.
  await row.getByRole("button", { name: "Törlés", exact: true }).click()
  await confirmDelete(page)
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row.getByRole("button")).toHaveText(["Visszaállítás"])
  await row.getByRole("button", { name: "Visszaállítás", exact: true }).click()
  await expect(row).toHaveCount(0)
  await button(page, "Lomtár").click()
  await expect(row).toContainText("Aktív")

  // The seed account holds the admin role, so it has no „Törlés” here, and
  // no state button either; it is not this account's own one any more.
  await openList(page, SEED_ACCOUNT.email)
  await rowOf(page, SEED_ACCOUNT.name)
    .getByRole("link", { name: SEED_ACCOUNT.name, exact: true })
    .click()
  // „Szerkesztés”, which asks about the same record, has arrived by then.
  await expect(
    page.getByRole("link", { name: "Szerkesztés", exact: true })
  ).toBeVisible()
  await expect(button(page, "Törlés")).toHaveCount(0)
  await expect(button(page, "Deaktiválás")).toHaveCount(0)
})

test("one's own account has no „Törlés”, and the server refuses it", async ({
  page,
}) => {
  await signIn(page)
  await openList(page, SEED_ACCOUNT.email)
  await rowOf(page, SEED_ACCOUNT.name)
    .getByRole("link", { name: SEED_ACCOUNT.name, exact: true })
    .click()
  // The other button of the page, which asks about the same record, has
  // arrived by then. The list's rows are `users.test.tsx`'s.
  await expect(
    page.getByRole("link", { name: "Szerkesztés", exact: true })
  ).toBeVisible()
  await expect(button(page, "Törlés")).toHaveCount(0)

  const id = /\/(\d+)\/show$/.exec(new URL(page.url()).pathname)?.[1]
  const single = await write(page, "DELETE", `/${id}`)
  expect(single.status()).toBe(403)
  expect(await single.json()).toMatchObject({ error: "user.own_state" })
  const bulk = await write(page, "POST", "/delete", { ids: [Number(id)] })
  expect(await bulk.json()).toMatchObject({
    results: [{ refusal: { error: "user.own_state" } }],
  })
})
