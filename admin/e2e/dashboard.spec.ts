/**
 * The dashboard, „Irányítópult”, in a real browser against backend3 (parity
 * NEW-12, NAV-02; ADR 0019 §6): the seed account, an administrator, sees the
 * waiting drafts and the post statistics, and its links lead to a draft's edit
 * page and to the list of the drafts; a real writer sees the statistics and is
 * not told of the drafts; and an account without a role gets the greeting.
 *
 * It needs the seed account and the seeded posts: `LOCO_ENV=e2e cargo loco db
 * seed`. The other spec files write posts in the same database at the same
 * time, and the server keeps the figures for a few minutes, so the tests
 * compare the page with the answer that it got, and rely only on the seeded
 * drafts, which are older than any draft that a test writes. The figures
 * themselves are tested on the server (`tests/models/dashboard.rs`).
 */
import { randomUUID } from "node:crypto"

import type { Browser, Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_POSTS } from "./seed-posts.ts"

/** The dashboard's endpoint. */
const DASHBOARD_PATH = "/api/admin/dashboard"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"

/** The invented password that a new account chooses. */
const OWN_PASSWORD = "saját jelszó 2027"

/** The titles of the seeded drafts, in the order the seed writes them. */
const SEED_DRAFTS = SEED_POSTS.filter(([, , , , published]) => !published).map(
  ([title]) => title
)

/** What the tests read of the answer (`DashboardResponse`). */
interface Answer {
  /** The waiting drafts, for an account that may see them. */
  readonly waiting_drafts?: {
    readonly total: number
    readonly oldest: readonly { readonly id: number; readonly title: string }[]
  }
  /** The post statistics, for an account that may see them. */
  readonly post_statistics?: {
    readonly months: readonly { readonly posts: number }[]
    readonly authors: { readonly rows: readonly NamedCount[] }
    readonly labels: { readonly rows: readonly NamedCount[] }
  }
}

/** An author or a label with its posts. */
interface NamedCount {
  /** Its name. */
  readonly name: string
  /** Its posts. */
  readonly posts: number
}

/**
 * Opens the dashboard anew and reads the answer that it shows.
 *
 * It leaves the admin first. A sign-in lands on the dashboard, whose own
 * request may still be under way: its answer would be taken for the new
 * page's, and its body is gone once the page is left.
 *
 * @param page - a signed-in page.
 * @returns the answer.
 */
async function openDashboard(page: Page): Promise<Answer> {
  await page.goto("about:blank")
  const answer = page.waitForResponse(
    (response) => new URL(response.url()).pathname === DASHBOARD_PATH
  )
  await page.goto("/admin")
  const response = await answer
  expect(response.status()).toBe(200)
  expect(response.headers()["cache-control"]).toBe("no-store")
  return (await response.json()) as Answer
}

/**
 * Checks that the page shows the post statistics of the answer.
 *
 * @param page - the dashboard's page.
 * @param statistics - the answer's section.
 */
async function expectStatistics(
  page: Page,
  statistics: Answer["post_statistics"]
) {
  const card = page.getByTestId("post-statistics")
  await expect(
    card.getByRole("heading", { name: "Közzétett bejegyzések" })
  ).toBeVisible()
  const { months, authors, labels } = statistics ?? {
    months: [],
    authors: { rows: [] },
    labels: { rows: [] },
  }
  expect(months).toHaveLength(12)
  // The seeded posts have dates of 2026: once they are more than a year old, a
  // run on a new database may count no post, and the card says that instead.
  if (months.every(({ posts }) => posts === 0)) {
    await expect(card).toContainText("nem volt közzétett bejegyzés")
    return
  }
  await expect(
    card.getByRole("table", { name: "Havonta" }).locator("tbody td")
  ).toHaveText(months.map(({ posts }) => String(posts)))
  for (const [name, rows] of [
    ["Szerzőnként", authors.rows],
    ["Címkénként", labels.rows],
  ] as const) {
    if (rows.length > 0) {
      await expect(
        card.getByRole("table", { name }).locator("tbody tr")
      ).toHaveText(rows.map((row) => `${row.name}${String(row.posts)}`))
    }
  }
}

/**
 * Creates an account with these roles through the API, and signs in with it in
 * a browser context of its own, up to the dashboard: a temporary password, and
 * the change to one of its own that the first sign-in asks for.
 *
 * @param browser - the test's browser.
 * @param admin - a page of the seed account.
 * @param roles - the roles.
 * @returns the account's page, on the dashboard.
 */
async function signInAs(
  browser: Browser,
  admin: Page,
  roles: readonly string[]
): Promise<Page> {
  const code = randomUUID().slice(0, 8)
  const email = `iranyitopult-${code}@example.org`
  const { origin } = new URL(admin.url())
  /** Sends a write of the accounts' API and reads its answer. */
  const write = async (path: string, method: string, data?: object) => {
    const answer = await admin.request.fetch(`${USERS_PATH}${path}`, {
      method,
      data,
      // A write with the session cookie needs the admin's origin (ADR 0044).
      headers: { Origin: origin },
    })
    expect(answer.ok(), `${method} ${path}: ${await answer.text()}`).toBe(true)
    return (await answer.json()) as Record<string, unknown>
  }
  const name = `Irma Minta ${code}`
  const { id, version } = await write("", "POST", { name, email })
  if (roles.length > 0) {
    await write(`/${String(id)}`, "PUT", {
      name,
      email,
      roles,
      extra_permissions: [],
      version,
    })
  }
  const issued = await write(`/${String(id)}/temporary-password`, "POST")
  const temporary = String(issued.password)

  const context = await browser.newContext({ baseURL: origin })
  const page = await context.newPage()
  await page.goto("/admin/login")
  await page.getByLabel(/^E-mail-cím/).fill(email)
  await page.getByLabel(/^Jelszó/).fill(temporary)
  await page.getByRole("button", { name: "Bejelentkezés" }).click()
  const forced = page.getByTestId("forced-password-change")
  await forced.locator('input[name="current_password"]').fill(temporary)
  await forced.locator('input[name="new_password"]').fill(OWN_PASSWORD)
  await forced.locator('input[name="repeated_password"]').fill(OWN_PASSWORD)
  await forced.getByRole("button", { name: "Jelszó módosítása" }).click()
  await expect(page.getByTestId("dashboard")).toBeVisible()
  return page
}

test.describe("the dashboard", () => {
  test("shows an administrator the waiting drafts and the post statistics", async ({
    page,
  }) => {
    await signIn(page)
    const answer = await openDashboard(page)
    await expectStatistics(page, answer.post_statistics)

    const card = page.getByTestId("waiting-drafts")
    const drafts = answer.waiting_drafts
    await expect(card).toContainText(
      `${String(drafts?.total)} piszkozat, a legrégebbi elöl`
    )
    // The seeded drafts are the oldest, so they lead the list.
    await expect(card.getByRole("listitem").getByRole("link")).toHaveText(
      drafts?.oldest.map(({ title }) => title) ?? []
    )
    expect(
      drafts?.oldest.slice(0, SEED_DRAFTS.length).map(({ title }) => title)
    ).toEqual(SEED_DRAFTS)
    await expect(
      page.getByText("Az adatok néhány percesek is lehetnek.")
    ).toBeVisible()

    // A draft's link opens its form.
    const [title] = SEED_DRAFTS
    await card.getByRole("link", { name: title, exact: true }).click()
    await expect(page).toHaveURL(
      new RegExp(`/admin/posts/${String(drafts?.oldest[0]?.id)}$`)
    )
    await expect(page.getByRole("textbox", { name: /^Cím/ })).toHaveValue(title)

    // The last link opens the list with its filter of the drafts pressed.
    await page.goBack()
    await page
      .getByTestId("waiting-drafts")
      .getByRole("link", { name: "Az összes piszkozat" })
      .click()
    await expect(page).toHaveURL(/\/admin\/posts\?/)
    await expect(
      page.getByRole("button", { name: "Piszkozat", exact: true })
    ).toHaveAttribute("aria-pressed", "true")
  })

  test("shows a writer the statistics and no word of the drafts", async ({
    page,
    browser,
  }) => {
    await signIn(page)
    const writer = await signInAs(browser, page, ["writer"])
    const answer = await openDashboard(writer)
    expect(Object.keys(answer)).toEqual(["post_statistics"])
    await expectStatistics(writer, answer.post_statistics)
    await expect(writer.getByTestId("waiting-drafts")).toHaveCount(0)
    await writer.context().close()
  })

  test("greets an account that may see no section", async ({
    page,
    browser,
  }) => {
    await signIn(page)
    const person = await signInAs(browser, page, [])
    expect(await openDashboard(person)).toEqual({})
    const dashboard = person.getByTestId("dashboard")
    await expect(dashboard).toContainText("Üdv a Verseghy-adminban!")
    await expect(dashboard).toContainText(
      "A menüben azt találod, amihez jogosultságod van."
    )
    await expect(dashboard.getByRole("heading")).toHaveCount(1)
    await expect(dashboard.getByRole("alert")).toHaveCount(0)
    await person.context().close()
  })
})
