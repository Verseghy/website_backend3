/**
 * The dashboard, „Irányítópult”, in a real browser against backend3 (parity
 * NEW-12, NAV-02; ADR 0019 §6): the seed account, an administrator, sees every
 * section, and one link of each kind leads where it says: to a draft, to the list
 * of the drafts, to a week of the canteen, to a post, to a page and to a person's
 * activity log; a real writer sees the statistics, the most-read posts and the
 * uploaded files, and a real secretary the canteen alone, and neither is told of
 * another section; and an account without a role gets the greeting.
 *
 * It needs the seed account and the seeded posts: `LOCO_ENV=e2e cargo loco db
 * seed`. The other spec files write posts in the same database at the same
 * time, and the server keeps the figures for a few minutes, so the tests
 * compare the page with the answer that it got, and rely only on the seeded
 * drafts, which are older than any draft that a test writes. The figures
 * themselves are tested on the server (`tests/models/dashboard*.rs`,
 * `tests/workers/scan_media_storage.rs`).
 *
 * One test makes the figures that no seed makes, an edit, two public reads and a
 * scan, and waits once until the server shows them all. The scan measures a
 * folder of the test's own in the media root of `config/e2e.yaml`, and runs with
 * the server's own command (`./backend3-cli.ts`).
 */
import { randomUUID } from "node:crypto"
import { mkdir, rm, writeFile } from "node:fs/promises"
import { fileURLToPath } from "node:url"

import type { Browser, Page } from "@playwright/test"

import { runTask } from "./backend3-cli.ts"
import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"
import { SEED_PAGES } from "./seed-pages.ts"
import { SEED_POSTS } from "./seed-posts.ts"
import { writtenLabelName } from "./written-labels.ts"

/** The dashboard's endpoint. */
const DASHBOARD_PATH = "/api/admin/dashboard"

/** The accounts' endpoint. */
const USERS_PATH = "/api/admin/users"

/** The invented password that a new account chooses. */
const OWN_PASSWORD = "saját jelszó 2027"

/** The media root of `config/e2e.yaml`, whose folders the scan measures. */
const MEDIA_ROOT = fileURLToPath(
  new URL("../../target/media/e2e/public/", import.meta.url)
)

/** How long the server keeps a section's figures (`CACHE_TTL` of
 * `src/domain/dashboard.rs`), so how long a new scan may stay unseen. */
const CACHE_MS = 3 * 60_000

/** How often the server writes the public reads that it counted
 * (`FLUSH_INTERVAL` of `src/workers/read_count_flush.rs`). */
const FLUSH_MS = 60_000

/** The titles of the seeded drafts, in the order the seed writes them. */
const SEED_DRAFTS = SEED_POSTS.filter(([, , , , published]) => !published).map(
  ([title]) => title
)

/** A seeded post that the website shows, which a test reads there. */
const [READ_POST] = SEED_POSTS.find(([, , , , published]) => published) ?? []

/** A seeded page that the website shows, which a test reads there. */
const [READ_PAGE, READ_PAGE_SLUG] =
  SEED_PAGES.find(([, , , published]) => published) ?? []

/** What the tests read of the answer (`DashboardResponse`). */
interface Answer {
  /** The weekdays without a menu, for an account that may see them. */
  readonly canteen_coverage?: {
    readonly weeks: readonly {
      readonly week: { readonly iso_year: number; readonly iso_week: number }
      readonly days: readonly string[]
    }[]
  }
  /** The most-read posts, for an account that may see them. */
  readonly most_read_posts?: MostRead
  /** The most-read pages, for an account that may see them. */
  readonly most_read_pages?: MostRead
  /** The edits of each person, for an administrator. */
  readonly edits_per_user?: {
    readonly rows: readonly {
      readonly id: number
      readonly name: string
      readonly active: boolean
    }[]
  }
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
  /** What the uploaded files take, for an account that may see it. */
  readonly media_storage?: {
    readonly measurement: {
      readonly total_files: number
      readonly places: readonly {
        readonly name: string
        readonly bytes: number
        readonly files: number
      }[]
    } | null
  }
}

/** The most-read records of both periods. */
interface MostRead {
  /** Those of the last 7 days. */
  readonly last_7_days: readonly { readonly title: string }[]
  /** Those of the last 30 days. */
  readonly last_30_days: readonly { readonly title: string }[]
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
 * Edits as the page's account: creates a label through the API and deletes it
 * for good, so that nothing but the three entries of the activity log stays.
 *
 * @param page - a signed-in page of an administrator.
 */
async function edit(page: Page) {
  // A write with the session cookie needs the admin's origin (ADR 0044).
  const headers = { Origin: new URL(page.url()).origin }
  const labels = "/api/admin/labels"
  const created = await page.request.post(labels, {
    headers,
    data: { name: writtenLabelName(randomUUID()), color: "#1E88E5" },
  })
  expect(created.status()).toBe(201)
  const { id } = (await created.json()) as { id: number }
  const deleted = await page.request.delete(`${labels}/${id}`, { headers })
  expect(deleted.status()).toBe(200)
  const purged = await page.request.post(`${labels}/${id}/purge`, { headers })
  expect(purged.status()).toBe(204)
}

/**
 * Reads the seeded post and the seeded page once each, as the website does.
 *
 * @param page - any page of the server; the public API asks for no session.
 */
async function readOnTheWebsite(page: Page) {
  const found = await page.request.get("/api/v1/posts/search", {
    params: { q: READ_POST ?? "" },
  })
  const { items } = (await found.json()) as {
    items: { id: number; title: string }[]
  }
  const post = items.find(({ title }) => title === READ_POST)
  for (const path of [
    `/posts/${String(post?.id)}`,
    `/pages/${String(READ_PAGE_SLUG)}`,
  ]) {
    const read = await page.request.get(`/api/v1${path}`)
    expect(read.status(), path).toBe(200)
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

  test("shows an administrator the canteen, the reads, the edits and the uploaded files, and each link leads on", async ({
    page,
  }) => {
    // The reads wait for the next flush, and a figure of before them, of before
    // the edit or of before the scan may stay in the server's cache.
    const shownWithin = FLUSH_MS + CACHE_MS + 30_000
    test.setTimeout(shownWithin + 2 * 60_000)
    const folder = `iranyitopult-${randomUUID().slice(0, 8)}`
    const path = `${MEDIA_ROOT}${folder}`
    await mkdir(`${path}/belső`, { recursive: true })
    try {
      await writeFile(`${path}/egy.bin`, Buffer.alloc(1024 * 1024))
      await writeFile(`${path}/belső/kettő.bin`, Buffer.alloc(512 * 1024))
      await runTask("enqueue_media_storage_scan")
    } finally {
      await rm(path, { recursive: true })
    }

    await signIn(page)
    await edit(page)
    await readOnTheWebsite(page)
    const figures = async () => {
      const response = await page.request.get(DASHBOARD_PATH)
      const answer = (await response.json()) as Answer
      return {
        folder: answer.media_storage?.measurement?.places.find(
          ({ name }) => name === folder
        ),
        editor: answer.edits_per_user?.rows.find(
          ({ name }) => name === SEED_ACCOUNT.name
        )?.active,
        post: answer.most_read_posts?.last_7_days.some(
          ({ title }) => title === READ_POST
        ),
        page: answer.most_read_pages?.last_7_days.some(
          ({ title }) => title === READ_PAGE
        ),
      }
    }
    await expect
      .poll(figures, { timeout: shownWithin, intervals: [1000, 5000] })
      .toEqual({
        folder: { kind: "folder", name: folder, bytes: 1_572_864, files: 2 },
        editor: true,
        post: true,
        page: true,
      })

    const answer = await openDashboard(page)
    expect(Object.keys(answer)).toEqual([
      "waiting_drafts",
      "canteen_coverage",
      "post_statistics",
      "most_read_posts",
      "most_read_pages",
      "edits_per_user",
      "media_storage",
    ])
    const card = page.getByTestId("media-storage")
    await expect(
      card.getByRole("heading", { name: "A feltöltött fájlok mérete" })
    ).toBeVisible()
    await expect(card).toContainText(
      `${String(answer.media_storage?.measurement?.total_files)} fájl`
    )
    await expect(card).toContainText(
      /Mérés: \d{4}\. \d{2}\. \d{2}\. \d{2}:\d{2}/
    )
    await expect(
      card.getByRole("row", { name: `${folder} 1,5 MB 2 fájl` })
    ).toBeVisible()

    // The seed has no more than a few menus in any fortnight.
    const canteen = page.getByTestId("canteen-coverage")
    const { week } = answer.canteen_coverage?.weeks[0] ?? {}
    const weekName = `${String(week?.iso_year)}. ${String(week?.iso_week)}. hét`
    const weekLink = canteen.getByRole("link", { name: weekName, exact: true })
    await expect(weekLink).toBeVisible()

    const people = page
      .getByTestId("edits-per-user")
      .getByRole("table", { name: "Felhasználónként" })
    await expect(people.locator("tbody th")).toHaveText(
      answer.edits_per_user?.rows.map(({ name, active }) =>
        active ? name : `${name} (inaktív)`
      ) ?? []
    )
    for (const [testId, records] of [
      ["most-read-posts", answer.most_read_posts],
      ["most-read-pages", answer.most_read_pages],
    ] as const) {
      for (const [name, rows] of [
        ["Utolsó 7 nap", records?.last_7_days],
        ["Utolsó 30 nap", records?.last_30_days],
      ] as const) {
        await expect(
          page
            .getByTestId(testId)
            .getByRole("table", { name })
            .locator("tbody th")
        ).toHaveText(rows?.map(({ title }) => title) ?? [])
      }
    }

    // On a phone nothing is wider than the screen.
    await page.setViewportSize({ width: 320, height: 640 })
    await expect(card.getByRole("table")).toBeVisible()
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= window.innerWidth
      )
    ).toBe(true)

    // The week opens in the week view.
    await weekLink.click()
    await expect(page).toHaveURL(
      `/admin/canteen_weeks/${String(week?.iso_year)}/${String(week?.iso_week)}`
    )
    await expect(
      page.getByRole("heading", { name: `${weekName} (` })
    ).toBeVisible()

    // A title opens the record's form.
    for (const [testId, title, resource] of [
      ["most-read-posts", READ_POST, "posts"],
      ["most-read-pages", READ_PAGE, "pages"],
    ] as const) {
      await openDashboard(page)
      await page
        .getByTestId(testId)
        .getByRole("table", { name: "Utolsó 7 nap" })
        .getByRole("link", { name: title, exact: true })
        .click()
      await expect(page).toHaveURL(new RegExp(`/admin/${resource}/\\d+$`))
      await expect(page.getByRole("textbox", { name: /^Cím/ })).toHaveValue(
        String(title)
      )
    }

    // A name opens the activity log, which then shows that person's entries.
    await openDashboard(page)
    await people
      .getByRole("link", { name: SEED_ACCOUNT.name, exact: true })
      .click()
    await expect(page).toHaveURL(/\/admin\/activity\?/)
    await expect(page.getByRole("combobox", { name: "Ki" })).toContainText(
      SEED_ACCOUNT.name
    )
    const actors = page
      .getByRole("table")
      .locator("tbody tr")
      .locator("td:nth-of-type(2)")
    await expect(actors.first()).toHaveText(SEED_ACCOUNT.name)
    expect(new Set(await actors.allTextContents())).toEqual(
      new Set([SEED_ACCOUNT.name])
    )
  })

  test("shows a secretary the weekdays without a menu alone", async ({
    page,
    browser,
  }) => {
    await signIn(page)
    const secretary = await signInAs(browser, page, ["secretary"])
    const answer = await openDashboard(secretary)
    expect(Object.keys(answer)).toEqual(["canteen_coverage"])
    await expect(
      secretary.getByRole("heading", { name: "Hétköznapok étlap nélkül" })
    ).toBeVisible()
    // The greeting and that card.
    await expect(
      secretary.getByTestId("dashboard").getByRole("heading")
    ).toHaveCount(2)
    await expect(secretary.getByTestId("media-storage")).toHaveCount(0)
    await secretary.context().close()
  })

  test("shows a writer the statistics and no word of the drafts or the edits", async ({
    page,
    browser,
  }) => {
    await signIn(page)
    const writer = await signInAs(browser, page, ["writer"])
    const answer = await openDashboard(writer)
    // A writer manages the media too.
    expect(Object.keys(answer)).toEqual([
      "post_statistics",
      "most_read_posts",
      "media_storage",
    ])
    await expectStatistics(writer, answer.post_statistics)
    await expect(writer.getByTestId("media-storage")).toBeVisible()
    await expect(writer.getByTestId("most-read-posts")).toBeVisible()
    for (const testId of [
      "waiting-drafts",
      "canteen-coverage",
      "most-read-pages",
      "edits-per-user",
    ]) {
      await expect(writer.getByTestId(testId)).toHaveCount(0)
    }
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
