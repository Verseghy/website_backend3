/**
 * The home page's notices, „Értesítések”, in a real browser against
 * backend3 (parity NEW-01, NEW-05; ADR 0010, ADR 0019 §5, ADR 0021 §5): a
 * notice created with its end of the visibility typed as Budapest's time,
 * sent as that wall time, which the server converts to the instant that it
 * stores and sends back unchanged, as an event's times (ADR 0097 §3, which
 * amends ADR 0010's "Wire formats" for it; research: DECISIONS R62 (D279)),
 * then edited, with the history showing both versions' ends and priorities,
 * and a revert that loads the first version but keeps the current end
 * (ADR 0097, which amends ADR 0092; research: DECISIONS R62 (D280)); the
 * list's row; a link that is neither a path of the site nor an address, and
 * a time that the spring change skips, each refused by the server at its
 * input; and the trash: „Törlés” from the list, the notice in „Lomtár”, and
 * „Visszaállítás”.
 *
 * The browser runs in American English and in New York's time zone, so a
 * screen that used the browser's own date and time input, or converted the
 * time with the browser's zone, would show `12/24/2026, 6:00 AM` or a time
 * hours off, and would save another time than the one typed.
 *
 * It needs the seed account, an admin, which holds `edit notices`. Each
 * test's notice is deleted for good when the test ends (`purgeNotices`), and
 * a test ends only once its page has read the notice that it created
 * (`save`). No other test writes notices, and none is seeded, so each test
 * searches the list for its own unique message.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { expect, signIn, test } from "./fixtures.ts"
import { SEED_ACCOUNT } from "./seed-account.ts"

/** The notices' endpoint. */
const NOTICES_PATH = "/api/admin/notices"

/** The path of one notice, which its edit page reads; the group is its id. */
const NOTICE_PATH = /^\/api\/admin\/notices\/(\d+)$/

/** The label of the save button that stays on the edit page. */
const GO_ON = "Mentés és szerkesztés"

/** The start of the Hungarian message of a link of neither shape. */
const INVALID_LINK = "A link a honlap egy címe legyen"

/** The start of the Hungarian message of a time that the spring change skips. */
const SKIPPED_TIME = "Ez az időpont nem létezik"

test.use({
  locale: "en-US",
  timezoneId: "America/New_York",
  // The refusal that the test provokes.
  expectedHttpErrors: [
    [{ status: 422, path: /^\/api\/admin\/notices$/ }],
    { scope: "test" },
  ],
})

/**
 * A unique message for a written notice.
 *
 * @returns the message, which ends in eight random characters.
 */
function writtenMessage(): string {
  return `E2E értesítés ${randomUUID().slice(0, 8)}`
}

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the message's textarea, the link's and the end's text inputs,
 *   the end's calendar button, the calendar that it opens, and a priority's
 *   radio button.
 */
function inputs(page: Page) {
  return {
    message: page.getByRole("textbox", { name: /^Üzenet/ }),
    link: page.getByRole("textbox", { name: /^Link/ }),
    end: page.getByRole("textbox", { name: /^Látható eddig/ }),
    endOpener: page.getByRole("button", { name: /^Látható eddig/ }),
    calendar: page.getByRole("dialog", { name: "Dátum kiválasztása" }),
    priority: (name: string) => page.getByRole("radio", { name, exact: true }),
  }
}

/** The ids of the notices that the running test has created. */
let written: number[] = []

/**
 * The status of the latest read of each notice by the running test's page
 * (`GET /api/admin/notices/{id}`), by the notice's id.
 */
let reads = new Map<number, number>()

test.beforeEach(({ page }) => {
  reads = new Map()
  page.on("response", (response) => {
    const read = NOTICE_PATH.exec(new URL(response.url()).pathname)
    if (read !== null && response.request().method() === "GET") {
      reads.set(Number(read[1]), response.status())
    }
  })
})

/**
 * Deletes the notices that the test created for good, whether they are
 * live, in the trash or already gone. Such a notice then answers `404` to a
 * read, as it should, and the page guard of `fixtures.ts` fails a test
 * whose page reads one after this hook: so the test must not end while its
 * page is still on the way to a read of one, which is why `save` waits for
 * the read of the edit page that a create opens. No other record refers to
 * a notice, so nothing keeps one from going for good.
 */
test.afterEach(async ({ page }) => {
  const ids = written
  written = []
  for (const id of ids) {
    // A write with the session cookie needs the admin's origin (ADR 0044).
    const headers = { Origin: new URL(page.url()).origin }
    const record = `${NOTICES_PATH}/${String(id)}`
    // `404` for a notice that the test itself moved already.
    const deleted = await page.request.delete(record, { headers })
    expect([200, 404]).toContain(deleted.status())
    const purged = await page.request.post(`${record}/purge`, { headers })
    expect([204, 404]).toContain(purged.status())
  }
})

/**
 * Presses a save button and waits for the server's answer. With the keyboard,
 * as in `post-forms.spec.ts`. A created notice joins {@link written}, and
 * after a create with {@link GO_ON} the function waits until the admin has
 * opened the new notice's edit page and that page has read it with a `200`.
 *
 * @param page - the test's page.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(NOTICES_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: GO_ON, exact: true }).press("Enter")
  const response = await answer
  const body = (await response.json()) as unknown
  if (response.status() === 201) {
    const { id } = body as { id: number }
    written.push(id)
    await expect(page).toHaveURL(new RegExp(`/admin/notices/${String(id)}$`))
    await expect
      .poll(() => reads.get(id), {
        message: `the edit page did not read notice ${String(id)}`,
      })
      .toBe(200)
  }
  return { status: response.status(), body }
}

/**
 * Opens the notice list searched for `message`.
 *
 * @param page - the test's page, signed in.
 * @param message - the test's unique message.
 */
async function openList(page: Page, message: string): Promise<void> {
  const filter = encodeURIComponent(JSON.stringify({ q: message }))
  await page.goto(`/admin/notices?filter=${filter}`)
}

/**
 * Signs in and opens the create page from the notice list, searched for the
 * test's own message.
 *
 * @param page - the test's page.
 * @param message - the test's unique message.
 */
async function openCreate(page: Page, message: string): Promise<void> {
  await signIn(page)
  await openList(page, message)
  await page.getByRole("link", { name: "Új", exact: true }).click()
  await expect(
    page.getByRole("heading", { name: "Értesítés létrehozása" })
  ).toBeVisible()
}

test.describe("the notices", () => {
  test("create a notice with a typed Budapest end, edit it, and show both versions in the history and the list", async ({
    page,
  }) => {
    const unique = writtenMessage()
    const { message, link, end, priority } = inputs(page)
    await openCreate(page, unique)
    await expect(priority("Alacsony")).toBeChecked()
    await message.fill(unique)
    await link.fill("/pages/felveteli")
    await priority("Magas").check()
    // Sent as typed: the server stores 11:00 in UTC, winter time.
    await end.fill("2026. 12. 24. 12:00")
    expect(await save(page, "POST")).toMatchObject({
      status: 201,
      body: {
        message: unique,
        link: "/pages/felveteli",
        priority: "high",
        visible_until: "2026-12-24 12:00:00",
      },
    })
    // Shown back as typed, in New York's English browser too.
    await expect(end).toHaveValue("2026. 12. 24. 12:00")
    await expect(priority("Magas")).toBeChecked()

    // Summer time, sent as typed as well.
    await end.fill("2027. 07. 01. 08:30")
    await priority("Közepes").check()
    expect(await save(page, "PUT")).toMatchObject({
      status: 200,
      body: { priority: "medium", visible_until: "2027-07-01 08:30:00" },
    })
    await expect(end).toHaveValue("2027. 07. 01. 08:30")

    // The history compares the two versions as the form shows them.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    for (const text of [
      "2026. 12. 24. 12:00",
      "2027. 07. 01. 08:30",
      "Magas",
      "Közepes",
    ]) {
      await expect(
        page.getByRole("cell", { name: text, exact: true })
      ).toBeVisible()
    }

    // A revert loads the first version but keeps the current end, and the
    // notice above the form names the kept field by its label.
    await page
      .getByRole("button", {
        name: "Visszaállítás erre a változatra: 1. változat",
      })
      .click()
    await expect(priority("Magas")).toBeChecked()
    await expect(end).toHaveValue("2027. 07. 01. 08:30")
    await expect(
      page.getByText(
        "Ez a mező a betöltött változatban másként állt, de a mostani értéke maradt: Látható eddig."
      )
    ).toBeVisible()
    expect(await save(page, "PUT")).toMatchObject({
      status: 200,
      body: { priority: "high", visible_until: "2027-07-01 08:30:00" },
    })

    // The list shows the reverted notice, between the tick box and the
    // buttons.
    await openList(page, unique)
    await expect(
      page.locator("table tbody tr td:not(:first-child):not(:last-child)")
    ).toHaveText([unique, "/pages/felveteli", "Magas", "2027. 07. 01. 08:30"])
  })

  test("refuse a link of neither shape and a skipped time at the server, at their inputs", async ({
    page,
  }) => {
    const unique = writtenMessage()
    const { message, link, end, endOpener, calendar } = inputs(page)
    await openCreate(page, unique)
    await message.fill(unique)
    await link.fill("www.example.org")
    expect(await save(page, "POST")).toMatchObject({
      status: 422,
      body: { error: "field_invalid_link", field: "link" },
    })
    await expect(link).toHaveAccessibleDescription(new RegExp(INVALID_LINK))
    await expect(page).toHaveURL(/\/admin\/notices\/create$/)

    // 02:30 on the last Sunday of March does not exist in Budapest: the
    // server refuses it at its input, as it refuses an event's.
    await link.fill("https://www.example.org")
    await end.fill("2027. 03. 28. 02:30")
    expect(await save(page, "POST")).toMatchObject({
      status: 422,
      body: { error: "field_invalid_time", field: "visible_until" },
    })
    await expect(end).toHaveAccessibleDescription(new RegExp(SKIPPED_TIME))
    await expect(page).toHaveURL(/\/admin\/notices\/create$/)

    // A day picked in the calendar over a field that holds no time gets its
    // last minute, also the day on which the clocks change. The day typed
    // alone names no time, but the calendar opens on it.
    await end.fill("2027. 03. 28.")
    await endOpener.click()
    await calendar
      .getByRole("button", { name: "2027. március 28., vasárnap" })
      .click()
    await expect(calendar).toBeHidden()
    await expect(end).toHaveValue("2027. 03. 28. 23:59")
    expect(await save(page, "POST")).toMatchObject({
      status: 201,
      body: {
        link: "https://www.example.org",
        priority: "low",
        visible_until: "2027-03-28 23:59:00",
      },
    })
  })

  test("move a notice to the trash from the list, and bring it back from „Lomtár”", async ({
    page,
  }) => {
    const unique = writtenMessage()
    const { message } = inputs(page)
    await openCreate(page, unique)
    await message.fill(unique)
    expect(await save(page, "POST")).toMatchObject({ status: 201 })

    await openList(page, unique)
    const row = page.getByRole("row", { name: new RegExp(unique) })
    await expect(row).toContainText("Nem jár le")
    await row.getByRole("button", { name: "Törlés", exact: true }).click()
    const dialog = page.getByRole("dialog")
    await expect(dialog).toContainText(unique)
    const deleted = page.waitForResponse(
      (response) =>
        NOTICE_PATH.test(new URL(response.url()).pathname) &&
        response.request().method() === "DELETE"
    )
    await dialog.getByRole("button", { name: "Törlés", exact: true }).click()
    expect((await deleted).status()).toBe(200)
    await expect(
      page.getByRole("row", { name: new RegExp(unique) })
    ).toHaveCount(0)

    await page.getByRole("button", { name: "Lomtár", exact: true }).click()
    const trashed = page.getByRole("row", { name: new RegExp(unique) })
    // The trash says who deleted it.
    await expect(trashed).toContainText(SEED_ACCOUNT.name)
    const restored = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname.endsWith("/restore") &&
        response.request().method() === "POST"
    )
    await trashed
      .getByRole("button", { name: "Visszaállítás", exact: true })
      .click()
    expect((await restored).status()).toBe(200)
    await expect(
      page.getByRole("row", { name: new RegExp(unique) })
    ).toHaveCount(0)
  })
})
