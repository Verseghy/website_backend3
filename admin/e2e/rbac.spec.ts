/**
 * The read-only „Szerepkörök” and „Jogosultságok” lists in a real browser
 * against backend3 (parity RBAC-03, RBAC-04): opened from the sidebar, every
 * role and every permission with its Hungarian name, and the server's counts.
 * Every test also passes the CSP and console guard of `fixtures.ts`, which a
 * missing Hungarian key fails in the CI build.
 *
 * Each check holds the table to the list's own answer. It needs the seed
 * account, which holds the admin role: `LOCO_ENV=e2e cargo loco db seed`
 * after the server has migrated `backend3_e2e` (the E2E CI job does both).
 */
import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"

/**
 * Opens a fixed list from the sidebar and returns the server's answer.
 *
 * @param page - the test's page, signed in.
 * @param name - the sidebar link, which is also the page's heading.
 * @param path - the list's endpoint.
 * @returns the rows the server answered.
 */
async function openList<Row>(
  page: Page,
  name: string,
  path: string
): Promise<readonly Row[]> {
  const answer = page.waitForResponse(
    (response) => new URL(response.url()).pathname === path
  )
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name, exact: true })
    .click()
  const response = await answer
  expect(response.status()).toBe(200)
  // A fixed list is asked without a query, which the server would refuse.
  expect(new URL(response.url()).search).toBe("")
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible()
  return ((await response.json()) as { data: readonly Row[] }).data
}

test("the roles list shows the four roles, their permissions and user counts", async ({
  page,
}) => {
  await signIn(page)
  const roles = await openList<{
    permissions: readonly string[]
    user_count: number
  }>(page, "Szerepkörök", "/api/admin/roles")

  const rows = page.locator("table tbody tr")
  await expect(rows.locator("td:first-child")).toHaveText([
    "Író",
    "Titkár",
    "Főszerkesztő",
    "Adminisztrátor",
  ])
  for (const [index, role] of roles.entries()) {
    const row = rows.nth(index)
    await expect(row.getByRole("listitem")).toHaveCount(role.permissions.length)
    await expect(row.locator("td:last-child")).toHaveText(
      role.user_count.toLocaleString("hu-HU")
    )
  }
  // The seed account is one of the admins, and the count leads to them.
  expect(roles[3]?.user_count).toBeGreaterThanOrEqual(1)
  const users = page.waitForResponse(
    (response) => new URL(response.url()).pathname === "/api/admin/users"
  )
  await rows.nth(3).getByRole("link").click()
  const answer = await users
  expect(new URL(answer.url()).searchParams.get("role")).toBe("admin")
  expect(((await answer.json()) as { total: number }).total).toBe(
    roles[3]?.user_count
  )
  await expect(
    page.getByRole("heading", { name: "Felhasználók", exact: true })
  ).toBeVisible()
  await expect(
    page.getByRole("combobox", { name: "Szerepkör", exact: true })
  ).toContainText("Adminisztrátor")
})

test("the permissions list shows the sixteen permissions and their roles", async ({
  page,
}) => {
  await signIn(page)
  const permissions = await openList<{
    roles: readonly string[]
    extra_user_count: number
  }>(page, "Jogosultságok", "/api/admin/permissions")
  expect(permissions).toHaveLength(16)

  const rows = page.locator("table tbody tr")
  await expect(rows).toHaveCount(16)
  for (const [index, permission] of permissions.entries()) {
    const row = rows.nth(index)
    await expect(row.getByRole("listitem")).toHaveCount(permission.roles.length)
    await expect(row.locator("td:last-child")).toHaveText(
      permission.extra_user_count.toLocaleString("hu-HU")
    )
  }
  const publish = rows.filter({ hasText: "Bejegyzések közzététele" })
  await expect(publish.getByRole("listitem")).toHaveText([
    "Főszerkesztő",
    "Adminisztrátor",
  ])
})
