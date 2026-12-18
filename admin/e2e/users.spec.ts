/**
 * The „Felhasználók” list and an account's page in a real browser against
 * backend3 (parity RBAC-02, NEW-10): search, each filter, the sign-in sort,
 * and the date filter, which shows and reads the Hungarian form whatever the
 * browser's language (ADR 0021 §5). Every test also passes the CSP and
 * console guard of `fixtures.ts`.
 *
 * The seed creates one account, which holds the admin role and has just
 * signed in, so each filter either keeps it or leaves it out; what else the
 * filters match is the server's (`tests/models/users_list.rs`). It needs the
 * seed: `LOCO_ENV=e2e cargo loco db seed` after the server has migrated
 * `backend3_e2e` (the E2E CI job does both).
 */
import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The accounts' list endpoint. */
const LIST_PATH = "/api/admin/users"

/**
 * Runs `action` and waits for the list request with the filter `name` =
 * `value` that it causes.
 *
 * @param page - the test's page.
 * @param name - the query parameter.
 * @param value - its value.
 * @param action - what makes the screen ask.
 * @returns the addresses of the accounts the server answered.
 */
async function listed(
  page: Page,
  name: string,
  value: string,
  action: () => Promise<unknown>
): Promise<readonly string[]> {
  const answer = page.waitForResponse((response) => {
    const url = new URL(response.url())
    return url.pathname === LIST_PATH && url.searchParams.get(name) === value
  })
  await action()
  const response = await answer
  expect(response.status(), response.url()).toBe(200)
  const { data } = (await response.json()) as {
    data: readonly { email: string }[]
  }
  return data.map(({ email }) => email)
}

/**
 * Signs in and opens the list from the sidebar.
 *
 * @param page - the test's page.
 */
async function openUsers(page: Page) {
  await signIn(page)
  await page
    .locator('[data-sidebar="content"]')
    .getByRole("link", { name: "Felhasználók", exact: true })
    .click()
  await expect(
    page.getByRole("heading", { name: "Felhasználók", exact: true })
  ).toBeVisible()
  await expect(seedRow(page)).toBeVisible()
}

/**
 * The seed account's row.
 *
 * @param page - the test's page.
 * @returns its locator.
 */
function seedRow(page: Page) {
  return page.locator("table tbody tr").filter({ hasText: SEED_ACCOUNT.email })
}

/**
 * Adds a filter from the filter button's menu.
 *
 * @param page - the test's page.
 * @param label - the filter's name.
 */
async function addFilter(page: Page, label: string) {
  await page.getByRole("button", { name: "Szűrő hozzáadása" }).click()
  await page.getByRole("menuitemcheckbox", { name: label, exact: true }).click()
}

test("the list shows the seed account, finds it without accents, and opens its page", async ({
  page,
}) => {
  await openUsers(page)
  const cells = seedRow(page).locator("td")
  await expect(cells).toHaveText([
    // The checkbox.
    "",
    SEED_ACCOUNT.name,
    SEED_ACCOUNT.email,
    "Adminisztrátor",
    "",
    "Aktív",
    // Signed in by this test: a Budapest date and time.
    /^\d{4}\. \d{2}\. \d{2}\. \d{2}:\d{2}$/,
    // No „Deaktiválás” on one's own account.
    "",
  ])
  expect(
    await listed(page, "q", "PROBA adminisztrator", () =>
      page
        .getByRole("textbox", { name: "Keresés" })
        .fill("PROBA adminisztrator")
    )
  ).toContain(SEED_ACCOUNT.email)

  await page.getByRole("link", { name: SEED_ACCOUNT.name, exact: true }).click()
  await expect(page.getByText("Állapot", { exact: true })).toBeVisible()
  await expect(page.getByText(SEED_ACCOUNT.email)).toBeVisible()
  expect(new URL(page.url()).pathname).toMatch(/^\/admin\/users\/\d+\/show$/)
})

test("the role, extra-permission and never-signed-in filters leave the seed account out", async ({
  page,
}) => {
  await openUsers(page)
  for (const [label, choice, name, value] of [
    ["Szerepkör", "Titkár", "role", "secretary"],
    [
      "Egyéni jogosultság",
      "Médiatár kezelése",
      "extra_permission",
      "manage media",
    ],
  ]) {
    await addFilter(page, label)
    await page.getByRole("combobox", { name: label, exact: true }).click()
    const emails = await listed(page, name, value, () =>
      page.getByRole("option", { name: choice, exact: true }).click()
    )
    expect(emails, name).not.toContain(SEED_ACCOUNT.email)
    await page.getByRole("button", { name: "Szűrő eltávolítása" }).click()
    await expect(seedRow(page)).toBeVisible()
  }
  expect(
    await listed(page, "never_signed_in", "true", () =>
      addFilter(page, "Soha nem lépett be")
    )
  ).not.toContain(SEED_ACCOUNT.email)
})

test.describe("in an English browser", () => {
  test.use({ locale: "en-US" })

  test("the date filter shows and reads the Hungarian form and sends an ISO day", async ({
    page,
  }) => {
    await openUsers(page)
    const label = "Utolsó belépés e nap előtt"
    await addFilter(page, label)
    const field = page.getByRole("textbox", { name: label })
    expect(
      await listed(page, "last_login_before", "2020-01-05", () =>
        field.fill("2020. 1. 5.")
      )
    ).not.toContain(SEED_ACCOUNT.email)
    await field.blur()
    await expect(field).toHaveValue("2020. 01. 05.")

    // The calendar button opens the browser's own calendar, which has no
    // part in the page, so its choice is played through the input behind.
    await page.getByRole("button", { name: label }).click()
    await page.keyboard.press("Escape")
    expect(
      await listed(page, "last_login_before", "9999-12-31", () =>
        page.locator('input[type="date"]').fill("9999-12-31")
      )
    ).toContain(SEED_ACCOUNT.email)
    await expect(field).toHaveValue("9999. 12. 31.")
  })
})

test("the last sign-in sorts both ways", async ({ page }) => {
  await openUsers(page)
  // The accounts that `user-forms.spec.ts` and `user-state.spec.ts` leave behind
  // never signed in, so a local database can have a page of them before the
  // seed account.
  await page.getByRole("textbox", { name: "Keresés" }).fill(SEED_ACCOUNT.email)
  await expect(page.locator("table tbody tr")).toHaveCount(1)
  const header = page
    .locator("table thead")
    .getByRole("button", { name: "Utolsó belépés" })
  for (const order of ["ASC", "DESC"]) {
    const emails = await listed(page, "order", order, () => header.click())
    expect(emails, order).toContain(SEED_ACCOUNT.email)
    expect(new URL(page.url()).searchParams.get("sort")).toBe("last_login_at")
  }
})
