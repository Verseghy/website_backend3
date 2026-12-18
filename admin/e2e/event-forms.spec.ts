/**
 * The event forms in a real browser against backend3 (parity EVT-02, EVT-03;
 * ADR 0010, ADR 0021 §5): an event created with its start and end typed as
 * Budapest wall times in the Hungarian form, saved and shown back unchanged,
 * then edited, with the history showing both versions' times; a whole-day
 * event made with the calendar, 00:00 to 23:59; and a time that the clocks
 * skip when summer time starts and an end before the start, refused by the
 * server at their inputs in Hungarian.
 *
 * The browser runs in American English and in New York's time zone, so a
 * screen that used the browser's own date and time input, or converted a
 * wall time with the browser's zone, would show `10/24/2026, 7:00 PM` or a
 * time hours off, and would save another instant than the one typed.
 *
 * It needs the seed account. The events have no trash yet, so each test's
 * event is moved out of the live events with `psql` when the test ends
 * (`database.ts`), and a test ends only once its page has read the event that
 * it created (`save`). Its title holds none of the terms that
 * `events.spec.ts` searches for at the same time.
 */
import { randomUUID } from "node:crypto"

import type { Page } from "@playwright/test"

import { updateOneRow } from "./database.ts"
import { expect, signIn, test } from "./fixtures.ts"

/** The events' endpoint. */
const EVENTS_PATH = "/api/admin/events"

/** The path of one event, which its edit page reads; the group is its id. */
const EVENT_PATH = /^\/api\/admin\/events\/(\d+)$/

/** The label of the save button that stays on the edit page. */
const GO_ON = "Mentés és szerkesztés"

/** The Hungarian message of a time that the spring change skips. */
const SKIPPED_TIME = "Ez az időpont nem létezik"

/** The Hungarian message of an end before the start. */
const ENDS_BEFORE_START = "Az esemény vége nem lehet a kezdete előtt."

test.use({
  locale: "en-US",
  timezoneId: "America/New_York",
  // The refusals that the test provokes.
  expectedHttpErrors: [
    [{ status: 422, path: /^\/api\/admin\/events$/ }],
    { scope: "test" },
  ],
})

/**
 * The form's inputs.
 *
 * @param page - the test's page.
 * @returns the four text inputs, the textarea, and the two invisible
 *   calendars behind the start and the end.
 */
function inputs(page: Page) {
  return {
    title: page.getByRole("textbox", { name: /^Cím/ }),
    description: page.getByRole("textbox", { name: /^Leírás/ }),
    // Exact: the colour picker beside it is „Szín kiválasztása”.
    color: page.getByRole("textbox", { name: "Szín", exact: true }),
    start: page.getByRole("textbox", { name: /^Kezdete/ }),
    end: page.getByRole("textbox", { name: /^Vége/ }),
    startCalendar: page.locator('input[type="date"]').nth(0),
    endCalendar: page.locator('input[type="date"]').nth(1),
  }
}

/** The ids of the events that the running test has created. */
let written: number[] = []

/**
 * The status of the latest read of each event by the running test's page
 * (`GET /api/admin/events/{id}`), by the event's id.
 */
let reads = new Map<number, number>()

test.beforeEach(({ page }) => {
  reads = new Map()
  page.on("response", (response) => {
    const read = EVENT_PATH.exec(new URL(response.url()).pathname)
    if (read !== null && response.request().method() === "GET") {
      reads.set(Number(read[1]), response.status())
    }
  })
})

/**
 * Moves the events that the test created out of the live ones. Such an event
 * then answers `404` to a read, as it should, and the page guard of
 * `fixtures.ts` fails a test whose page reads one after this hook: so the
 * test must not end while its page is still on the way to a read of one,
 * which is why `save` waits for the read of the edit page that a create
 * opens.
 */
test.afterEach(async () => {
  const ids = written
  written = []
  for (const id of ids) {
    await updateOneRow(
      `UPDATE events SET deleted_at = CURRENT_TIMESTAMP WHERE id = ${String(id)} AND deleted_at IS NULL`
    )
  }
})

/**
 * Presses a save button and waits for the server's answer. With the keyboard,
 * as in `page-forms.spec.ts`: the notice of a refused save lies over the
 * buttons. A created event joins {@link written}.
 *
 * After a create with {@link GO_ON}, it also waits until the admin has opened
 * the new event's edit page and that page has read the event with a `200`.
 * ra-core's edit page sends that read only once its session check,
 * `/auth/me`, has answered: up to a few hundred milliseconds after the `201`.
 * A test that ended at the `201` let `afterEach` move the event out of the
 * live ones in that time, and the read's `404` failed the page guard.
 *
 * @param page - the test's page.
 * @param button - the button's label.
 * @param method - `POST` for a create, `PUT` for an edit.
 * @returns the answer's status and body.
 */
async function save(page: Page, button: string, method: "POST" | "PUT") {
  const answer = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname.startsWith(EVENTS_PATH) &&
      response.request().method() === method
  )
  await page.getByRole("button", { name: button, exact: true }).press("Enter")
  const response = await answer
  const body = (await response.json()) as unknown
  if (response.status() === 201) {
    const { id } = body as { id: number }
    written.push(id)
    if (button === GO_ON) {
      await expect(page).toHaveURL(new RegExp(`/admin/events/${String(id)}$`))
      // The listener of `beforeEach` has heard the read even if it came
      // before this line.
      await expect
        .poll(() => reads.get(id), {
          message: `the edit page did not read event ${String(id)}`,
        })
        .toBe(200)
    }
  }
  return { status: response.status(), body }
}

/**
 * Signs in and opens the create page from the event list, searched for the
 * test's own title.
 *
 * @param page - the test's page.
 * @param title - the test's unique title.
 */
async function openCreate(page: Page, title: string): Promise<void> {
  await signIn(page)
  const filter = encodeURIComponent(JSON.stringify({ q: title }))
  await page.goto(`/admin/events?filter=${filter}`)
  await page.getByRole("link", { name: "Új", exact: true }).click()
  await expect(
    page.getByRole("heading", { name: "Esemény létrehozása" })
  ).toBeVisible()
}

/**
 * A unique title for a written event.
 *
 * @returns the title, which ends in eight random characters.
 */
function uniqueTitle(): string {
  return `E2E esemény ${randomUUID().slice(0, 8)}`
}

test.describe("the event forms", () => {
  test("create an event with typed Budapest times, edit it, and show both versions in the history", async ({
    page,
  }) => {
    const unique = uniqueTitle()
    const { title, description, color, start, end } = inputs(page)
    await openCreate(page, unique)
    await title.fill(unique)
    await description.fill("Kirándulás a Mátrába")
    await color.fill("#FDD835")
    await start.fill("2026. 10. 24. 19:00")
    await end.fill("2026.10.26. 18:00")
    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 201,
      body: {
        title: unique,
        description: "Kirándulás a Mátrába",
        color: "#FDD835",
        starts_at: "2026-10-24 19:00:00",
        ends_at: "2026-10-26 18:00:00",
      },
    })
    await expect(page).toHaveURL(/\/admin\/events\/\d+$/)
    // Shown back as typed, in New York's English browser too.
    await expect(start).toHaveValue("2026. 10. 24. 19:00")
    await expect(end).toHaveValue("2026. 10. 26. 18:00")

    await start.fill("2026. 10. 24. 20:15")
    expect(await save(page, GO_ON, "PUT")).toMatchObject({
      status: 200,
      body: {
        starts_at: "2026-10-24 20:15:00",
        ends_at: "2026-10-26 18:00:00",
      },
    })
    await expect(start).toHaveValue("2026. 10. 24. 20:15")

    // The history compares the two versions' times as Budapest wall times.
    await page.getByRole("button", { name: "Előzmények", exact: true }).click()
    await expect(
      page.getByRole("cell", { name: "2026. 10. 24. 19:00", exact: true })
    ).toBeVisible()
    await expect(
      page.getByRole("cell", { name: "2026. 10. 24. 20:15", exact: true })
    ).toBeVisible()

    // The list shows the edited event.
    await page.goto(
      `/admin/events?filter=${encodeURIComponent(JSON.stringify({ q: unique }))}`
    )
    await expect(page.locator("table tbody tr td")).toHaveText([
      unique,
      "Kirándulás a Mátrába",
      "2026. 10. 24. 20:15",
      "2026. 10. 26. 18:00",
    ])
  })

  test("make a whole-day event with the calendar, 00:00 to 23:59 (EVT-03)", async ({
    page,
  }) => {
    const unique = uniqueTitle()
    const { title, color, start, end, startCalendar, endCalendar } =
      inputs(page)
    await openCreate(page, unique)
    await title.fill(unique)
    await color.fill("#43A047")
    // The calendar popup is the browser's own; its input takes the day.
    await startCalendar.fill("2026-12-01")
    await endCalendar.fill("2026-12-01")
    await expect(start).toHaveValue("2026. 12. 01. 00:00")
    await expect(end).toHaveValue("2026. 12. 01. 23:59")
    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 201,
      body: {
        title: unique,
        description: null,
        starts_at: "2026-12-01 00:00:00",
        ends_at: "2026-12-01 23:59:00",
      },
    })
  })

  test("refuse a time that the clocks skip and an end before the start, at their inputs", async ({
    page,
  }) => {
    const unique = uniqueTitle()
    const { title, color, start, end } = inputs(page)
    await openCreate(page, unique)
    await title.fill(unique)
    await color.fill("#1E88E5")
    // 02:30 on the last Sunday of March does not exist in Budapest.
    await start.fill("2026. 03. 29. 02:30")
    await end.fill("2026. 03. 29. 04:00")
    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 422,
      body: { error: "field_invalid_time", field: "starts_at" },
    })
    await expect(start).toHaveAccessibleDescription(new RegExp(SKIPPED_TIME))
    await expect(page).toHaveURL(/\/admin\/events\/create$/)

    // 03:30 exists, and 01:00 before it is a time before the start.
    await start.fill("2026. 03. 29. 03:30")
    await end.fill("2026. 03. 29. 01:00")
    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 422,
      body: { error: "event.ends_before_start", field: "ends_at" },
    })
    await expect(end).toHaveAccessibleDescription(new RegExp(ENDS_BEFORE_START))

    await end.fill("2026. 03. 29. 04:00")
    expect(await save(page, GO_ON, "POST")).toMatchObject({
      status: 201,
      body: {
        starts_at: "2026-03-29 03:30:00",
        ends_at: "2026-03-29 04:00:00",
      },
    })
  })
})
