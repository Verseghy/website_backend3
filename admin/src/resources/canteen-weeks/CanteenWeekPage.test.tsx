/**
 * The canteen's week view „Heti étlap” (ADR 0018 §4.2) mounted as `main.tsx`
 * mounts the admin, over one `fetch` stub that plays `/api/admin/auth/me`,
 * `/api/admin/canteen-weeks/defaults` and the weeks of
 * `/api/admin/canteen-weeks/{isoYear}/{isoWeek}`. Which days a week holds is
 * the server's (`tests/requests/admin_canteen_weeks.rs`, and
 * `e2e/canteen-weeks.spec.ts` against backend3); these tests check what the
 * screen shows, where its buttons and links lead, and what it asks for: the
 * read-only grid of an account that may only list the weeks, and the week
 * editor of one that may save them, whose saves the stub records (`PUT` on
 * a week's path, ADR 0018 §4.4), with the dish pickers over
 * `/api/admin/dishes` and `/api/admin/dishes/picker`, and the grid's
 * keyboard (§4.2), which `e2e/canteen-week-keyboard.spec.ts` enters a whole
 * week with in a browser. The test setup fails a test on a missing Hungarian
 * key. Every day is invented.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent, { type UserEvent } from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { CanteenWeekRequest } from "@/bindings/CanteenWeekRequest"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
import type { DishResponse } from "@/bindings/DishResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { Weekday } from "@/bindings/Weekday"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { readListsAgain } from "@/resources/trash/trash-cache"
import { adminRoutes } from "@/router"
import { overtakenRead } from "@/test/overtaken-read"
import { held, settled } from "@/test/saved-form"

import { canteenWeekQueryKey } from "./canteen-week-query"

/** A Monday with two main dishes in their slot order and a soup between. */
const MONDAY: CanteenDayResponse = {
  id: 7,
  date: "2026-12-28",
  weekday: "monday",
  dishes: [
    { id: 11, name: "Zöldborsóleves", course: "soup" },
    { id: 12, name: "Lencsefőzelék", course: "main_dish" },
    { id: 10, name: "Rakott krumpli", course: "main_dish" },
  ],
  dish_ids: [12, 11, 10],
  version: "2026-12-11T08:00:00Z",
}

/** A Friday on New Year's Day, of the next calendar year. */
const FRIDAY: CanteenDayResponse = {
  id: 8,
  date: "2027-01-01",
  weekday: "friday",
  dishes: [
    { id: 14, name: "Húsleves", course: "soup" },
    { id: 13, name: "Palacsinta", course: "dessert" },
  ],
  dish_ids: [14, 13],
  version: "2026-12-11T08:00:01Z",
}

/** A Saturday school day, entered with the single-day form. */
const SATURDAY: CanteenDayResponse = {
  id: 9,
  date: "2027-01-02",
  weekday: "saturday",
  dishes: [
    { id: 14, name: "Húsleves", course: "soup" },
    { id: 10, name: "Rakott krumpli", course: "main_dish" },
  ],
  dish_ids: [14, 10],
  version: "2026-12-11T08:00:02Z",
}

/** 2026-W53, the week of the year's end, with two weekdays and a Saturday. */
const W53: CanteenWeekResponse = {
  iso_year: 2026,
  iso_week: 53,
  weekdays: [
    { date: "2026-12-28", weekday: "monday", day: MONDAY },
    { date: "2026-12-29", weekday: "tuesday", day: null },
    { date: "2026-12-30", weekday: "wednesday", day: null },
    { date: "2026-12-31", weekday: "thursday", day: null },
    { date: "2027-01-01", weekday: "friday", day: FRIDAY },
  ],
  weekend: [SATURDAY],
  previous: { iso_year: 2026, iso_week: 52 },
  next: { iso_year: 2027, iso_week: 1 },
}

/**
 * An empty week of the tests.
 *
 * @param isoYear - its ISO year.
 * @param isoWeek - its number.
 * @param days - its Monday to Friday.
 * @param around - the weeks before and after it.
 * @returns the week as the server answers it.
 */
function emptyWeek(
  isoYear: number,
  isoWeek: number,
  days: readonly string[],
  around: Pick<CanteenWeekResponse, "previous" | "next">
): CanteenWeekResponse {
  const names = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
  ] as const
  return {
    iso_year: isoYear,
    iso_week: isoWeek,
    weekdays: names.map((weekday, index) => ({
      date: days[index] ?? "",
      weekday,
      day: null,
    })),
    weekend: [],
    ...around,
  }
}

/** 2027-W01, which follows 2026-W53. */
const W01 = emptyWeek(
  2027,
  1,
  ["2027-01-04", "2027-01-05", "2027-01-06", "2027-01-07", "2027-01-08"],
  {
    previous: { iso_year: 2026, iso_week: 53 },
    next: { iso_year: 2027, iso_week: 2 },
  }
)

/** 2099-W52, the last week whose days can be stored. */
const LAST = emptyWeek(
  2099,
  52,
  ["2099-12-21", "2099-12-22", "2099-12-23", "2099-12-24", "2099-12-25"],
  { previous: { iso_year: 2099, iso_week: 51 }, next: null }
)

/** The weeks that the stub answers, by their path. */
const WEEKS: Readonly<Record<string, CanteenWeekResponse>> = {
  "/api/admin/canteen-weeks/2026/53": W53,
  "/api/admin/canteen-weeks/2027/1": W01,
  "/api/admin/canteen-weeks/2099/52": LAST,
}

/**
 * Access to the canteen's screens that lists the weeks without saving them,
 * which shows the read-only grid. No role holds it today, since `edit
 * canteens` gives both (ADR 0018 §4.8), but the screen follows the access
 * map, not the roles.
 */
const CANTEEN_ACCESS: MeResponse["access"] = {
  canteen_weeks: ["list"],
  canteen_days: ["list", "show", "create", "edit", "history"],
  dishes: ["list", "show", "create", "edit", "history"],
}

/** The secretary's access to the canteen's screens, as the server sends it. */
const EDITOR_ACCESS: MeResponse["access"] = {
  ...CANTEEN_ACCESS,
  canteen_weeks: ["list", "edit"],
}

/** The version of every invented dish. */
const DISH_VERSION = "2026-12-01T08:00:00Z"

/** The invented dishes that the weeks name, and one more main dish. */
const DISHES: readonly DishResponse[] = [
  {
    id: 10,
    name: "Rakott krumpli",
    course: "main_dish",
    version: DISH_VERSION,
  },
  { id: 11, name: "Zöldborsóleves", course: "soup", version: DISH_VERSION },
  { id: 12, name: "Lencsefőzelék", course: "main_dish", version: DISH_VERSION },
  { id: 13, name: "Palacsinta", course: "dessert", version: DISH_VERSION },
  { id: 14, name: "Húsleves", course: "soup", version: DISH_VERSION },
  { id: 15, name: "Túrós csusza", course: "main_dish", version: DISH_VERSION },
]

/**
 * What the dish picker's stub answers: the dishes whose name contains the
 * term, in one group of each course, the slot's course first, each used on
 * as many days as its id.
 *
 * @param query - the picker's query, `q` and `course`.
 * @returns the answer.
 */
function pickerAnswer(query: URLSearchParams): DishPickerResponse {
  const term = (query.get("q") ?? "").trim().toLowerCase()
  const slot = query.get("course")
  const meal: readonly DishCourse[] = ["soup", "main_dish", "dessert"]
  return {
    groups: [
      ...meal.filter((course) => course === slot),
      ...meal.filter((course) => course !== slot),
    ]
      .map((course) => ({
        course,
        dishes: DISHES.filter(
          (dish) =>
            dish.course === course && dish.name.toLowerCase().includes(term)
        ).map(({ id, name }) => ({
          id,
          name,
          days: id,
          last_used: null,
          exact: term !== "" && name.toLowerCase() === term,
        })),
      }))
      .filter(({ dishes }) => dishes.length > 0),
  }
}

/**
 * An invented account with `edit canteens`, as the secretary has it.
 *
 * @param access - its access map.
 * @returns the answer of `/auth/me`.
 */
function me(access: MeResponse["access"] = CANTEEN_ACCESS): MeResponse {
  return {
    pid: "7a3e9c52-81b4-4d6f-a2c5-5b7d9e1f3a6c",
    name: "Próba Titkár",
    email: "titkar@example.test",
    scope: "admin",
    roles: ["secretary"],
    permissions: ["edit events", "edit canteens", "edit colleagues"],
    is_admin: false,
    totp_enabled: false,
    version: "2026-12-11T08:00:00.000001Z",
    access,
  }
}

/** The answer of a week that the server refuses. */
const NOT_FOUND = {
  error: "not_found",
  description: "Not found",
  field: null,
  params: {},
}

/** Options of {@link mountWeeks}. */
interface MountOptions {
  /** The address that the admin opens. */
  readonly at?: string
  /** The account's access map. */
  readonly access?: MeResponse["access"]
  /** Answers a week's path with a server failure this many times first. */
  readonly failures?: number
  /** Answers the opening week's path with a server failure this many times first. */
  readonly defaultsFailures?: number
  /**
   * Answers a week save, `PUT` on a week's path; by default the week that
   * the stub holds for the path.
   *
   * @param body - the save's parsed request.
   * @param count - how many saves came before it.
   */
  readonly save?: (body: unknown, count: number) => Response | Promise<Response>
  /**
   * The weeks that the stub answers, by their path, which a test may change
   * between two reads; by default {@link WEEKS}.
   */
  readonly weeks?: Record<string, CanteenWeekResponse>
  /**
   * What the answer to the first read of a week waits for. It says what was
   * stored when the week was asked.
   */
  readonly firstRead?: Promise<void>
}

/**
 * Mounts the admin at `at`, signed in with `access`.
 *
 * @param options - see {@link MountOptions}.
 * @returns the week view's requests sent so far, the memory router, the
 *   parsed bodies of the week saves, and the query client.
 */
function mountWeeks({
  at = "/admin/canteen_weeks",
  access,
  failures = 0,
  defaultsFailures = 0,
  save,
  weeks = { ...WEEKS },
  firstRead,
}: MountOptions = {}) {
  let waitsFor = firstRead
  let failing = failures
  let failingDefaults = defaultsFailures
  const saves: unknown[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const { pathname } = url
    if (pathname === "/api/admin/auth/me") {
      return Response.json(me(access))
    }
    if (init?.method === "PUT") {
      const body: unknown = JSON.parse(String(init.body))
      saves.push(body)
      const stored = weeks[pathname]
      return save !== undefined
        ? save(body, saves.length - 1)
        : stored === undefined
          ? Response.json(NOT_FOUND, { status: 404 })
          : Response.json(stored)
    }
    if (pathname === "/api/admin/dishes/picker") {
      return Response.json(pickerAnswer(url.searchParams))
    }
    if (pathname === "/api/admin/dishes") {
      // The slots' names (`getMany`, by id).
      const ids = url.searchParams.getAll("id").map(Number)
      const data = DISHES.filter(({ id }) => ids.includes(id))
      return Response.json({ data, total: data.length })
    }
    if (pathname === "/api/admin/canteen-weeks/defaults") {
      if (failingDefaults > 0) {
        failingDefaults -= 1
        return new Response("upstream", { status: 503 })
      }
      return Response.json({ week: { iso_year: 2026, iso_week: 53 } })
    }
    if (pathname.startsWith("/api/admin/canteen-weeks/") && failing > 0) {
      failing -= 1
      return new Response("upstream", { status: 503 })
    }
    const week = weeks[pathname]
    if (week !== undefined) {
      const wait = waitsFor
      waitsFor = undefined
      await wait
      return Response.json(week)
    }
    if (pathname.startsWith("/api/admin/canteen-weeks/")) {
      return Response.json(NOT_FOUND, { status: 404 })
    }
    throw new Error(`unexpected request: ${pathname}`)
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const queryClient = createAdminQueryClient()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: createResourceHandlers(),
          fetch,
          sessionExpiry,
        })}
        authProvider={createAuthProvider({
          apiBaseUrl: "/api/admin",
          fetch,
          sessionExpiry,
        })}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [at] }
  )
  render(<RouterProvider router={router} />)
  const requests = () =>
    fetch.mock.calls
      .map(([input]) => String(input))
      .filter((url) => url.startsWith("/api/admin/canteen-weeks"))
  return { requests, router, saves, queryClient }
}

/** The label of 2026-W53, as ADR 0018 §4.2 writes a week. */
const W53_LABEL = "2026. 53. hét (dec. 28. – jan. 1.)"

/**
 * The texts of each row's cells of a table, the header first, each list of
 * dishes as its items.
 *
 * @param table - the table.
 * @returns one array per row.
 */
function cells(table: HTMLElement) {
  return within(table)
    .getAllByRole("row")
    .map((row) =>
      [...row.querySelectorAll("th, td")].map((cell) => {
        const items = [...cell.querySelectorAll("li")]
        return items.length > 0
          ? items.map((item) => item.textContent)
          : cell.textContent
      })
    )
}

/**
 * Expects the read's rejections in `console.error`, where ra-core's
 * `useDataProvider` logs each failed call, and nothing else there: a
 * missing Hungarian key is still a failure.
 *
 * @param messages - the message keys that the rejections may carry.
 * @returns the check, to call once the test has seen the screen's answer.
 */
function expectRejections(...messages: string[]): () => void {
  const spy = vi.spyOn(console, "error").mockImplementation(() => undefined)
  return () => {
    expect(spy).toHaveBeenCalled()
    for (const [error] of spy.mock.calls) {
      expect(error).toBeInstanceOf(Error)
      expect(messages).toContain((error as Error).message)
    }
  }
}

const { week: texts } = hu.canteen

beforeEach(() => {
  localStorage.clear()
})

describe("the „Heti étlap” screen", () => {
  it("opens on the week that the server names and puts it in the address", async () => {
    const { requests, router } = mountWeeks()
    expect(
      await screen.findByRole("heading", { name: W53_LABEL })
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/canteen_weeks/2026/53")
    // The opening week replaced the screen's own address.
    expect(router.state.historyAction).toBe("REPLACE")
    expect(requests()).toEqual([
      "/api/admin/canteen-weeks/defaults",
      "/api/admin/canteen-weeks/2026/53",
    ])
    expect(
      screen.getByRole("heading", { name: "Heti étlap", level: 2 })
    ).toBeInTheDocument()
  })

  it("shows Monday to Friday with their dates and dishes by course, and the weekend apart", async () => {
    mountWeeks({ at: "/admin/canteen_weeks/2026/53" })
    const week = await screen.findByRole("table", { name: W53_LABEL })
    // The links stand behind the access gates, which answer a moment later.
    await screen.findByRole("link", {
      name: "2026. 12. 28. étlapjának szerkesztése",
    })
    expect(cells(week)).toEqual([
      [texts.columns.day, texts.columns.dishes, texts.columns.actions],
      [
        "Hétfő2026. 12. 28.",
        [
          "Leves: Zöldborsóleves",
          "Főétel: Lencsefőzelék",
          "Főétel: Rakott krumpli",
        ],
        texts.edit,
      ],
      ["Kedd2026. 12. 29.", texts.no_menu, texts.create],
      ["Szerda2026. 12. 30.", texts.no_menu, texts.create],
      ["Csütörtök2026. 12. 31.", texts.no_menu, texts.create],
      [
        "Péntek2027. 01. 01.",
        ["Leves: Húsleves", "Desszert: Palacsinta"],
        texts.edit,
      ],
    ])
    const weekend = screen.getByRole("table", { name: texts.weekend })
    expect(cells(weekend)).toEqual([
      [texts.columns.day, texts.columns.dishes, texts.columns.actions],
      [
        "Szombat2027. 01. 02.",
        ["Leves: Húsleves", "Főétel: Rakott krumpli"],
        texts.edit,
      ],
    ])
    expect(screen.getByText(texts.weekend_help)).toBeInTheDocument()
    // The dates stay in the API's form in their time elements.
    expect(screen.getByText("2027. 01. 01.")).toHaveAttribute(
      "dateTime",
      "2027-01-01"
    )
  })

  it("links a day's edit form and an empty weekday's create form with its date", async () => {
    mountWeeks({ at: "/admin/canteen_weeks/2026/53" })
    expect(
      await screen.findByRole("link", {
        name: "2026. 12. 28. étlapjának szerkesztése",
      })
    ).toHaveAttribute("href", "/admin/canteen_days/7")
    expect(
      screen.getByRole("link", {
        name: "2027. 01. 02. étlapjának szerkesztése",
      })
    ).toHaveAttribute("href", "/admin/canteen_days/9")
    const create = screen.getByRole("link", {
      name: "Étlap felvétele erre a napra: 2026. 12. 29.",
    })
    const href = new URL(
      create.getAttribute("href") ?? "",
      "https://backend3.example"
    )
    expect(href.pathname).toBe("/admin/canteen_days/create")
    expect(JSON.parse(href.searchParams.get("source") ?? "")).toEqual({
      date: "2026-12-29",
    })
  })

  it("offers no link to an account that may not write canteen days", async () => {
    mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: { canteen_weeks: ["list"] },
    })
    await screen.findByRole("table", { name: W53_LABEL })
    // The sidebar asks the same access map, so its answers are in.
    const sidebar = document.querySelector('[data-sidebar="content"]')
    await within(sidebar as HTMLElement).findByRole("link", {
      name: "Heti étlap",
    })
    expect(screen.queryByRole("link", { name: /szerkesztése/u })).toBeNull()
    expect(screen.queryByRole("link", { name: /Étlap felvétele/u })).toBeNull()
  })

  it("steps to the next week and back, each in the address", async () => {
    const user = userEvent.setup()
    const { requests, router } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
    })
    await screen.findByRole("heading", { name: W53_LABEL })
    await user.click(screen.getByRole("link", { name: texts.next }))
    expect(
      await screen.findByRole("heading", {
        name: "2027. 1. hét (jan. 4. – jan. 8.)",
      })
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/canteen_weeks/2027/1")
    expect(screen.getByRole("link", { name: texts.previous })).toHaveAttribute(
      "href",
      "/admin/canteen_weeks/2026/53"
    )
    await user.click(screen.getByRole("link", { name: texts.previous }))
    expect(
      await screen.findByRole("heading", { name: W53_LABEL })
    ).toBeInTheDocument()
    // Each week is read again when it is shown.
    expect(requests()).toEqual([
      "/api/admin/canteen-weeks/2026/53",
      "/api/admin/canteen-weeks/2027/1",
      "/api/admin/canteen-weeks/2026/53",
    ])
  })

  it("offers no next week after the last one whose days can be stored", async () => {
    mountWeeks({ at: "/admin/canteen_weeks/2099/52" })
    await screen.findByRole("heading", {
      name: "2099. 52. hét (dec. 21. – dec. 25.)",
    })
    expect(screen.queryByRole("link", { name: texts.next })).toBeNull()
    expect(screen.getByRole("button", { name: texts.next })).toBeDisabled()
    expect(screen.getByRole("link", { name: texts.previous })).toHaveAttribute(
      "href",
      "/admin/canteen_weeks/2099/51"
    )
  })

  it("says so for a week that the server refuses, and leads to the opening week", async () => {
    const logged = expectRejections("errors.not_found")
    const user = userEvent.setup()
    const { router } = mountWeeks({ at: "/admin/canteen_weeks/2027/53" })
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(hu.errors.not_found)
    // A refusal would be the same again: no „Frissítés”.
    expect(within(alert).queryByRole("button")).toBeNull()
    await user.click(within(alert).getByRole("link", { name: texts.opening }))
    await screen.findByRole("heading", { name: W53_LABEL })
    expect(router.state.location.pathname).toBe("/admin/canteen_weeks/2026/53")
    logged()
  })

  it.each([
    "/admin/canteen_weeks/abc/1",
    "/admin/canteen_weeks/2026",
    "/admin/canteen_weeks/2026/53/x",
  ])(
    "answers %s, which names no week, as not found without asking the server",
    async (at) => {
      const { requests } = mountWeeks({ at })
      const alert = await screen.findByRole("alert")
      expect(alert).toHaveTextContent(hu.errors.not_found)
      expect(requests()).toEqual([])
    }
  )

  it("offers „Frissítés” after a failed read, which reads the week again", async () => {
    const logged = expectRejections("ra.notification.http_error")
    const user = userEvent.setup()
    mountWeeks({ at: "/admin/canteen_weeks/2026/53", failures: 1 })
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(hu.ra.notification.http_error)
    await user.click(within(alert).getByRole("button", { name: "Frissítés" }))
    expect(
      await screen.findByRole("heading", { name: W53_LABEL })
    ).toBeInTheDocument()
    logged()
  })

  it("offers only „Frissítés” when the opening week cannot be read, which asks for it again", async () => {
    const logged = expectRejections("ra.notification.http_error")
    const user = userEvent.setup()
    const { requests, router } = mountWeeks({ defaultsFailures: 1 })
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(hu.ra.notification.http_error)
    // The link to the opening week would lead to this same address.
    expect(within(alert).queryByRole("link")).toBeNull()
    expect(router.state.location.pathname).toBe("/admin/canteen_weeks")
    await user.click(within(alert).getByRole("button", { name: "Frissítés" }))
    expect(
      await screen.findByRole("heading", { name: W53_LABEL })
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/canteen_weeks/2026/53")
    expect(requests()).toEqual([
      "/api/admin/canteen-weeks/defaults",
      "/api/admin/canteen-weeks/defaults",
      "/api/admin/canteen-weeks/2026/53",
    ])
    logged()
  })

  it("shows a day that was brought back while the week was read for the first time", async () => {
    // The read that is given up ends in an `AbortError`, which ra-core logs
    // here alone: jsdom's `DOMException` is not Node's.
    const logged = expectRejections("This operation was aborted")
    const path = "/api/admin/canteen-weeks/2026/53"
    const [monday, ...others] = W53.weekdays
    const without = { ...monday, day: null }
    const weeks = { [path]: { ...W53, weekdays: [without, ...others] } }
    const first = held<void>()
    const { queryClient, requests } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      weeks,
      firstRead: first.promise,
    })
    await waitFor(() => expect(requests()).toEqual([path]))
    weeks[path] = W53
    // What „Visszavonás” in the notice of the day's delete does.
    void readListsAgain(queryClient, ["canteen_days"])
    await waitFor(() => expect(requests()).toEqual([path, path]))
    first.letGo()
    await settled()
    expect(await screen.findByText("Főétel: Lencsefőzelék")).toBeInTheDocument()
    logged()
    // A week that is shown is not read again (the editor's form).
    await readListsAgain(queryClient, ["canteen_days"])
    await settled()
    expect(requests()).toHaveLength(2)
  })

  it("is linked from the sidebar for an account with `edit canteens`, between the dishes and the canteen days", async () => {
    mountWeeks()
    await screen.findByRole("heading", { name: W53_LABEL })
    const sidebar = document.querySelector('[data-sidebar="content"]')
    expect(sidebar).not.toBeNull()
    const links = within(sidebar as HTMLElement)
    expect(links.getByRole("link", { name: "Heti étlap" })).toHaveAttribute(
      "href",
      "/admin/canteen_weeks"
    )
    // The sidebar lists the resources in the order that App.tsx registers
    // them; this account may list these three only.
    await links.findByRole("link", { name: "Menzanapok" })
    const canteen = ["Ételek", "Heti étlap", "Menzanapok"]
    expect(
      links
        .getAllByRole("link")
        .map((link) => link.textContent.trim())
        .filter((name) => canteen.includes(name))
    ).toEqual(canteen)
  })

  it("is closed to an account without access, which reads no week", async () => {
    const { requests, router } = mountWeeks({
      access: { canteen_days: ["list"] },
    })
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/access-denied")
    })
    expect(requests()).toEqual([])
  })
})

const { slots } = hu.resources.canteen_days
const { picker } = hu.app.form

/** The labels of a row's slots, in their order. */
const SLOT_LABELS = [slots.first, slots.second, slots.third] as const

/**
 * The group of a weekday's slots in the week editor.
 *
 * @param shown - the weekday's date as the row shows it, `2026. 12. 29.`.
 * @returns the group, which its row's heading names.
 */
function rowGroup(shown: string): Promise<HTMLElement> {
  return screen.findByRole("group", {
    name: (name) => name.includes(shown),
  })
}

/**
 * The button of a slot of a row.
 *
 * @param row - the row's group.
 * @param slot - the slot's index, 0 to 2.
 * @returns the button, which says „Kiválasztás” on an empty slot and
 *   „Csere” on a filled one.
 */
function slotButton(row: HTMLElement, slot: 0 | 1 | 2): HTMLElement {
  return within(row).getByRole("button", {
    name: new RegExp(
      `^${SLOT_LABELS[slot]} (${picker.choose}|${picker.replace})$`
    ),
  })
}

/**
 * The dish that a slot of a row shows.
 *
 * @param row - the row's group.
 * @param slot - the slot's index, 0 to 2.
 * @returns its name, or `undefined` for an empty slot.
 */
function slotDish(row: HTMLElement, slot: 0 | 1 | 2): string | undefined {
  const field = slotButton(row, slot).closest('[data-slot="form-item"]')
  return field?.querySelector("li")?.textContent ?? undefined
}

/**
 * Fills a slot of a row with a dish through its picker.
 *
 * @param row - the row's group.
 * @param slot - the slot's index, 0 to 2.
 * @param name - the dish's name.
 */
async function choose(
  row: HTMLElement,
  slot: 0 | 1 | 2,
  name: string
): Promise<void> {
  await userEvent.click(slotButton(row, slot))
  // The option names the dish and how often it is used.
  await userEvent.click(
    await screen.findByRole("option", { name: new RegExp(`^${name} `) })
  )
  await waitFor(() => {
    expect(slotDish(row, slot)).toBe(name)
  })
}

/**
 * Takes a dish off its slot.
 *
 * @param row - the row's group.
 * @param name - the dish's name.
 */
async function takeOff(row: HTMLElement, name: string): Promise<void> {
  await userEvent.click(
    within(row).getByRole("button", {
      name: picker.remove.replace("%{name}", name),
    })
  )
}

/**
 * Picks the highlighted dish of the open search with Enter, once the search
 * has answered what was typed.
 *
 * @param user - the test's user, whose keys go to the search box.
 * @param name - the dish that the answer lists first.
 */
async function pickHighlighted(user: UserEvent, name: string): Promise<void> {
  const search = await screen.findByRole("combobox", { name: picker.search })
  await waitFor(() => {
    expect(
      screen.getByRole("listbox", { name: picker.offered })
    ).toHaveAttribute("aria-busy", "false")
  })
  const highlighted = document.getElementById(
    search.getAttribute("aria-activedescendant") ?? ""
  )
  expect(highlighted).toHaveTextContent(new RegExp(`^${name} `))
  await user.keyboard("{Enter}")
}

/** The save of {@link W53} as loaded. */
const W53_AS_LOADED: CanteenWeekRequest = {
  days: [
    {
      date: "2026-12-28",
      loaded: { id: 7, version: MONDAY.version },
      dish_ids: [12, 11, 10],
    },
    { date: "2026-12-29", loaded: null, dish_ids: [null, null, null] },
    { date: "2026-12-30", loaded: null, dish_ids: [null, null, null] },
    { date: "2026-12-31", loaded: null, dish_ids: [null, null, null] },
    {
      date: "2027-01-01",
      loaded: { id: 8, version: FRIDAY.version },
      dish_ids: [14, 13, null],
    },
  ],
}

/** The path of {@link W53}. */
const W53_PATH = "/api/admin/canteen-weeks/2026/53"

/**
 * An answer of the stub's server.
 *
 * @param status - its status.
 * @param error - its error code.
 * @param field - the field it names, or `null`.
 * @returns the envelope.
 */
function refusal(status: number, error: string, field: string | null) {
  return Response.json(
    { error, description: "refused", field, params: {} },
    { status }
  )
}

describe("the week editor", () => {
  beforeEach(() => {
    toast.dismiss()
  })

  it("offers three dish pickers on each weekday, with the loaded dishes in their slots, and saves the week as loaded", async () => {
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
    })
    await screen.findByRole("table", { name: W53_LABEL })
    expect(screen.getByText(texts.help)).toBeInTheDocument()
    const monday = await rowGroup("2026. 12. 28.")
    // The slots keep the day's slot order, not the courses'.
    await waitFor(() => {
      expect([0, 1, 2].map((slot) => slotDish(monday, slot as 0))).toEqual([
        "Lencsefőzelék",
        "Zöldborsóleves",
        "Rakott krumpli",
      ])
    })
    const tuesday = await rowGroup("2026. 12. 29.")
    for (const slot of [0, 1, 2] as const) {
      expect(slotButton(tuesday, slot)).toHaveAccessibleName(
        `${SLOT_LABELS[slot]} ${picker.choose}`
      )
    }
    // A day keeps its link to its form, for its history and its trash; an
    // empty weekday is entered here.
    expect(
      await screen.findByRole("link", {
        name: "2026. 12. 28. étlapjának szerkesztése",
      })
    ).toHaveAttribute("href", "/admin/canteen_days/7")
    expect(screen.queryByRole("link", { name: /Étlap felvétele/u })).toBeNull()
    // The weekend stays read-only.
    expect(
      screen.getByRole("table", { name: texts.weekend })
    ).toBeInTheDocument()

    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(saves).toEqual([W53_AS_LOADED])
  })

  it("enters a day with two main dishes, which the save's answer puts in the grid", async () => {
    const tuesday: CanteenDayResponse = {
      id: 20,
      date: "2026-12-29",
      weekday: "tuesday",
      dishes: [
        { id: 15, name: "Túrós csusza", course: "main_dish" },
        { id: 12, name: "Lencsefőzelék", course: "main_dish" },
      ],
      dish_ids: [15, 12],
      version: "2026-12-21T09:00:00Z",
    }
    const saved: CanteenWeekResponse = {
      ...W53,
      weekdays: W53.weekdays.with(1, {
        date: "2026-12-29",
        weekday: "tuesday",
        day: tuesday,
      }),
    }
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
      save: () => Response.json(saved),
    })
    const row = await rowGroup("2026. 12. 29.")
    // The second slot offers main dishes first, the third desserts; a main
    // dish is picked there all the same.
    await choose(row, 1, "Túrós csusza")
    await choose(row, 2, "Lencsefőzelék")
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(saves).toEqual([
      {
        days: W53_AS_LOADED.days.with(1, {
          date: "2026-12-29",
          loaded: null,
          dish_ids: [null, 15, 12],
        }),
      },
    ])
    // The new day is the answer's, with its id: its form is linked now.
    expect(
      await screen.findByRole("link", {
        name: "2026. 12. 29. étlapjának szerkesztése",
      })
    ).toHaveAttribute("href", "/admin/canteen_days/20")
    const after = await rowGroup("2026. 12. 29.")
    await waitFor(() => {
      expect(slotDish(after, 0)).toBe("Túrós csusza")
    })
    expect(slotDish(after, 1)).toBe("Lencsefőzelék")
    expect(slotDish(after, 2)).toBeUndefined()
    // A second save states the new day and its version.
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual({
      days: W53_AS_LOADED.days.with(1, {
        date: "2026-12-29",
        loaded: { id: 20, version: tuesday.version },
        dish_ids: [15, 12, null],
      }),
    })
  })

  it("keeps what is picked and taken off while a save is under way, unsaved, and shows the other rows as stored", async () => {
    const day = (
      id: number,
      date: string,
      weekday: Weekday,
      dish_ids: number[]
    ) => ({
      date,
      weekday,
      day: {
        id,
        date,
        weekday,
        dishes: DISHES.filter((dish) => dish_ids.includes(dish.id)).map(
          ({ id, name, course }) => ({ id, name, course })
        ),
        dish_ids,
        version: "2026-12-21T09:00:00Z",
      },
    })
    const saved: CanteenWeekResponse = {
      ...W53,
      weekdays: W53.weekdays
        .with(1, day(20, "2026-12-29", "tuesday", [15, 12]))
        .with(3, day(21, "2026-12-31", "thursday", [10, 13])),
    }
    const answer = held<Response>()
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
      save: (_, count) =>
        count === 0 ? answer.promise : held<Response>().promise,
    })
    const rows = {
      tuesday: await rowGroup("2026. 12. 29."),
      wednesday: await rowGroup("2026. 12. 30."),
      thursday: await rowGroup("2026. 12. 31."),
      friday: await rowGroup("2027. 01. 01."),
    }
    await choose(rows.tuesday, 1, "Túrós csusza")
    await choose(rows.tuesday, 2, "Lencsefőzelék")
    await choose(rows.thursday, 1, "Rakott krumpli")
    await choose(rows.thursday, 2, "Palacsinta")
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })

    // In a row that the save fills, in one that it leaves empty, and in one
    // that it sends as it was loaded.
    await choose(rows.tuesday, 0, "Húsleves")
    await choose(rows.wednesday, 1, "Lencsefőzelék")
    await takeOff(rows.friday, "Palacsinta")
    answer.letGo(Response.json(saved))
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    // The saved week is on the screen: the new days have their forms' links.
    await screen.findByRole("link", {
      name: "2026. 12. 29. étlapjának szerkesztése",
    })

    /** What each slot of a row shows. */
    const dishes = (row: HTMLElement) =>
      ([0, 1, 2] as const).map((slot) => slotDish(row, slot))
    // The server closed the gap of the row that nobody touched meanwhile.
    await waitFor(() => {
      expect(dishes(rows.thursday)).toEqual([
        "Rakott krumpli",
        "Palacsinta",
        undefined,
      ])
    })
    expect(dishes(rows.tuesday)).toEqual([
      "Húsleves",
      "Túrós csusza",
      "Lencsefőzelék",
    ])
    expect(dishes(rows.wednesday)).toEqual([
      undefined,
      "Lencsefőzelék",
      undefined,
    ])
    expect(dishes(rows.friday)).toEqual(["Húsleves", undefined, undefined])

    // The next save sends them, over the days and versions of the first one.
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    const stored = { version: "2026-12-21T09:00:00Z" }
    expect(saves[1]).toEqual({
      days: [
        W53_AS_LOADED.days[0],
        {
          date: "2026-12-29",
          loaded: { id: 20, ...stored },
          dish_ids: [14, 15, 12],
        },
        { date: "2026-12-30", loaded: null, dish_ids: [null, 12, null] },
        {
          date: "2026-12-31",
          loaded: { id: 21, ...stored },
          dish_ids: [10, 13, null],
        },
        { ...W53_AS_LOADED.days[4], dish_ids: [14, null, null] },
      ],
    })
  })

  it("leaves the next week alone, which the editor went on to during the save", async () => {
    const answer = held<Response>()
    const { router, saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
      save: () => answer.promise,
    })
    await rowGroup("2026. 12. 28.")
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    await userEvent.click(screen.getByRole("link", { name: texts.next }))
    const monday = await rowGroup("2027. 01. 04.")
    await choose(monday, 0, "Húsleves")
    answer.letGo(Response.json(W53))
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/canteen_weeks/2027/1")
    expect(slotDish(monday, 0)).toBe("Húsleves")
  })

  it("reads the days that are on their way again after a save, and keeps the saved week when an older answer comes last", async () => {
    const { queryClient, saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
    })
    await rowGroup("2026. 12. 28.")
    const days = overtakenRead(queryClient, ["canteen_days", "getList", {}])
    // As a window does that gets the focus back after a while.
    const reading = held<CanteenWeekResponse>()
    const queryKey = canteenWeekQueryKey(2026, 53)
    void queryClient
      .fetchQuery({ queryKey, queryFn: () => reading.promise })
      .catch(() => {
        // Given up by the save.
      })
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(saves).toHaveLength(1)
    await days.expectNewAnswer()
    reading.letGo(W01)
    await waitFor(() => expect(queryClient.isFetching()).toBe(0))
    await settled()
    expect(queryClient.getQueryData(queryKey)).toEqual(W53)
  })

  it("moves with Tab from slot to slot, row by row, with a day's link after its slots, and to „Mentés” after the last row", async () => {
    mountWeeks({ at: "/admin/canteen_weeks/2026/53", access: EDITOR_ACCESS })
    const monday = await rowGroup("2026. 12. 28.")
    await waitFor(() => {
      expect(slotDish(monday, 2)).toBe("Rakott krumpli")
    })
    // The links stand behind the access gates, which answer a moment later.
    await screen.findByRole("link", {
      name: "2027. 01. 01. étlapjának szerkesztése",
    })
    expect(screen.getByText(texts.keyboard)).toBeInTheDocument()
    const steps: HTMLElement[] = []
    for (const { date, day } of W53.weekdays) {
      const shown = `${date.replaceAll("-", ". ")}.`
      const row = await rowGroup(shown)
      steps.push(...([0, 1, 2] as const).map((slot) => slotButton(row, slot)))
      if (day !== null) {
        steps.push(
          screen.getByRole("link", { name: `${shown} étlapjának szerkesztése` })
        )
      }
    }
    steps.push(screen.getByRole("button", { name: "Mentés" }))
    expect(steps).toHaveLength(18)
    steps[0]?.focus()
    for (const step of steps.slice(1)) {
      await userEvent.tab()
      expect(step).toHaveFocus()
    }
    // And back, row by row.
    for (const step of steps.slice(0, -1).reverse()) {
      await userEvent.tab({ shift: true })
      expect(step).toHaveFocus()
    }
  })

  it("shows the course of each slot, soup, main dish and dessert on an empty row and the dishes' own on a filled one", async () => {
    mountWeeks({ at: "/admin/canteen_weeks/2026/53", access: EDITOR_ACCESS })
    /**
     * What a row's slots say of their courses.
     *
     * @param row - the row's group.
     * @returns the slots' descriptions, in their order.
     */
    const described = (row: HTMLElement) =>
      ([0, 1, 2] as const).map((slot) => {
        const ids = slotButton(row, slot).getAttribute("aria-describedby") ?? ""
        return document.getElementById(ids)?.textContent
      })
    expect(described(await rowGroup("2026. 12. 29."))).toEqual([
      "Fogás: Leves",
      "Fogás: Főétel",
      "Fogás: Desszert",
    ])
    const monday = await rowGroup("2026. 12. 28.")
    await waitFor(() => {
      expect(described(monday)).toEqual([
        "Fogás: Főétel",
        "Fogás: Leves",
        "Fogás: Főétel",
      ])
    })
  })

  it("enters a row by keyboard alone, two main dishes included, leaves an empty row out, and saves", async () => {
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2027/1",
      access: EDITOR_ACCESS,
    })
    const user = userEvent.setup()
    const monday = await rowGroup("2027. 01. 04.")
    /**
     * Types a part of a dish's name on the focused slot, waits for the
     * answer, picks the highlighted dish with Enter and goes on with Tab.
     *
     * @param row - the slot's row.
     * @param slot - the slot's index.
     * @param typed - what is typed.
     * @param name - the dish that the search highlights first.
     */
    const enter = async (
      row: HTMLElement,
      slot: 0 | 1 | 2,
      typed: string,
      name: string
    ) => {
      await waitFor(() => {
        expect(slotButton(row, slot)).toHaveFocus()
      })
      await user.keyboard(typed)
      await pickHighlighted(user, name)
      await waitFor(() => {
        expect(slotDish(row, slot)).toBe(name)
      })
      await waitFor(() => {
        expect(slotButton(row, slot)).toHaveFocus()
      })
      await user.tab()
    }
    slotButton(monday, 0).focus()
    await enter(monday, 0, "hús", "Húsleves")
    await enter(monday, 1, "túrós", "Túrós csusza")
    // The third slot offers desserts first: its course is switched with the
    // arrow keys, one Tab after the search box, and the slot shows it.
    await user.keyboard("{Enter}")
    const search = await screen.findByRole("combobox", { name: picker.search })
    await waitFor(() => {
      expect(search).toHaveFocus()
    })
    await user.tab()
    expect(
      screen.getByRole("radio", { name: hu.enums.dish_course.dessert })
    ).toHaveFocus()
    await user.keyboard("{ArrowUp}")
    expect(
      screen.getByRole("radio", { name: hu.enums.dish_course.main_dish })
    ).toBeChecked()
    expect(within(monday).getAllByText("Fogás: Főétel")).toHaveLength(2)
    await user.tab({ shift: true })
    expect(search).toHaveFocus()
    await user.keyboard("krumpli")
    await pickHighlighted(user, "Rakott krumpli")
    await waitFor(() => {
      expect(slotButton(monday, 2)).toHaveFocus()
    })
    // A wrong dish goes with Backspace, and another one is typed in its place.
    await user.keyboard("{Backspace}")
    expect(slotDish(monday, 2)).toBeUndefined()
    await user.keyboard("lencse")
    await pickHighlighted(user, "Lencsefőzelék")
    await waitFor(() => {
      expect(slotButton(monday, 2)).toHaveFocus()
    })
    // Tuesday to Friday stay empty: twelve slots, then „Mentés”.
    for (let step = 0; step < 13; step += 1) {
      await user.tab()
    }
    expect(screen.getByRole("button", { name: "Mentés" })).toHaveFocus()
    await user.keyboard("{Enter}")
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(saves).toEqual([
      {
        days: W01.weekdays.map(({ date }, index) => ({
          date,
          loaded: null,
          dish_ids: index === 0 ? [14, 15, 12] : [null, null, null],
        })),
      },
    ])
  })

  it("asks in the page before a save that empties a loaded day's row, and saves only after „Mentés és törlés”", async () => {
    const confirm = vi.spyOn(window, "confirm")
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
    })
    const friday = await rowGroup("2027. 01. 01.")
    await waitFor(() => {
      expect(slotDish(friday, 0)).toBe("Húsleves")
    })
    await takeOff(friday, "Húsleves")
    await takeOff(friday, "Palacsinta")
    const save = screen.getByRole("button", { name: "Mentés" })
    await userEvent.click(save)
    const question = await screen.findByRole("dialog", {
      name: texts.confirm_trash.title,
    })
    expect(
      within(question).getByText(texts.confirm_trash.content)
    ).toBeInTheDocument()
    expect(
      within(question)
        .getAllByRole("listitem")
        .map((item) => item.textContent)
    ).toEqual(["Péntek, 2027. 01. 01."])
    await userEvent.click(
      within(question).getByRole("button", { name: hu.ra.action.cancel })
    )
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(saves).toEqual([])
    // The question comes again with the next save, and its answer sends it.
    await userEvent.click(save)
    await userEvent.click(
      within(
        await screen.findByRole("dialog", { name: texts.confirm_trash.title })
      ).getByRole("button", { name: texts.confirm_trash.confirm })
    )
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(saves).toEqual([
      {
        days: W53_AS_LOADED.days.with(4, {
          date: "2027-01-01",
          loaded: { id: 8, version: FRIDAY.version },
          dish_ids: [null, null, null],
        }),
      },
    ])
    expect(confirm).not.toHaveBeenCalled()
  })

  it("asks nothing about a day that was loaded without a dish, also when another row is emptied", async () => {
    // research: DECISIONS R78 (D359): the one imported day without a dish.
    const wednesday: CanteenDayResponse = {
      id: 40,
      date: "2026-12-30",
      weekday: "wednesday",
      dishes: [],
      dish_ids: [],
      version: "2026-12-11T08:00:03Z",
    }
    const week: CanteenWeekResponse = {
      ...W53,
      weekdays: W53.weekdays.with(2, {
        date: "2026-12-30",
        weekday: "wednesday",
        day: wednesday,
      }),
    }
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
      weeks: { ...WEEKS, [W53_PATH]: week },
    })
    const loaded = W53_AS_LOADED.days.with(2, {
      date: "2026-12-30",
      loaded: { id: 40, version: wednesday.version },
      dish_ids: [null, null, null],
    })
    // Another weekday changes; the untouched day goes as it was loaded.
    const tuesday = await rowGroup("2026. 12. 29.")
    await choose(tuesday, 0, "Húsleves")
    await choose(tuesday, 1, "Túrós csusza")
    const save = screen.getByRole("button", { name: "Mentés" })
    await userEvent.click(save)
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(screen.queryByRole("dialog")).toBeNull()
    const changed = loaded.with(1, {
      date: "2026-12-29",
      loaded: null,
      dish_ids: [14, 15, null],
    })
    expect(saves).toEqual([{ days: changed }])
    // The stub answers the week as loaded, without Tuesday's day. Emptying
    // Friday's row asks about Friday alone.
    const friday = await rowGroup("2027. 01. 01.")
    await takeOff(friday, "Húsleves")
    await takeOff(friday, "Palacsinta")
    await userEvent.click(save)
    const question = await screen.findByRole("dialog", {
      name: texts.confirm_trash.title,
    })
    expect(
      within(question)
        .getAllByRole("listitem")
        .map((item) => item.textContent)
    ).toEqual(["Péntek, 2027. 01. 01."])
    expect(saves).toHaveLength(1)
  })

  it("shows a refusal of a row's slots at the row, and one of a slot at its slot", async () => {
    const logged = expectRejections(
      "errors.canteen.dish_count",
      "errors.field_unavailable_record"
    )
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
      save: (_, count) =>
        count === 0
          ? refusal(422, "canteen.dish_count", "days.1.dish_ids")
          : refusal(422, "field_unavailable_record", "days.0.dish_ids.2"),
    })
    const tuesday = await rowGroup("2026. 12. 29.")
    await choose(tuesday, 0, "Húsleves")
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    expect(
      await within(tuesday).findByText(hu.errors["canteen.dish_count"])
    ).toBeInTheDocument()
    expect(screen.queryByText(texts.saved)).toBeNull()
    // The next save asks the server again, which refuses Monday's dish.
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    const monday = await rowGroup("2026. 12. 28.")
    expect(
      await within(monday).findByText(hu.errors.field_unavailable_record)
    ).toBeInTheDocument()
    expect(
      within(tuesday).queryByText(hu.errors["canteen.dish_count"])
    ).toBeNull()
    expect(saves).toHaveLength(2)
    logged()
  })

  it.each([
    ["the row", "canteen.dish_count", "days.1.dish_ids"],
    ["another slot of it", "canteen.dish_repeated", "days.1.dish_ids.1"],
  ] as const)(
    "tells in a notice of a refused row that was corrected during the save: %s",
    async (_what, code, field) => {
      const logged = expectRejections(`errors.${code}`)
      const answer = held<Response>()
      const { saves } = mountWeeks({
        at: "/admin/canteen_weeks/2026/53",
        access: EDITOR_ACCESS,
        save: (_, count) =>
          count === 0 ? answer.promise : held<Response>().promise,
      })
      const tuesday = await rowGroup("2026. 12. 29.")
      await choose(tuesday, 0, "Húsleves")
      await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
      await waitFor(() => {
        expect(saves).toHaveLength(1)
      })
      await choose(tuesday, 2, "Lencsefőzelék")
      answer.letGo(refusal(422, code, field))
      const save = screen.getByRole("button", { name: "Mentés" })
      await waitFor(() => {
        expect(save).toBeEnabled()
      })
      await settled()

      expect(within(tuesday).queryByText(hu.errors[code])).toBeNull()
      expect(
        await screen.findByText(
          `A mentés nem sikerült. Kedd, 2026. 12. 29.: ${hu.errors[code]} Ha közben már javítottad, mentsd el újra!`
        )
      ).toBeVisible()
      await userEvent.click(save)
      await waitFor(() => {
        expect(saves).toHaveLength(2)
      })
      expect(saves[1]).toEqual({
        days: W53_AS_LOADED.days.with(1, {
          date: "2026-12-29",
          loaded: null,
          dish_ids: [14, null, 12],
        }),
      })
      logged()
    }
  )

  it("shows a refusal at its row when only another row was changed during the save", async () => {
    const logged = expectRejections("errors.canteen.dish_count")
    const answer = held<Response>()
    const { saves } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
      save: () => answer.promise,
    })
    const tuesday = await rowGroup("2026. 12. 29.")
    await choose(tuesday, 0, "Húsleves")
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    // The same dish as in the refused row.
    await choose(await rowGroup("2026. 12. 30."), 0, "Húsleves")
    answer.letGo(refusal(422, "canteen.dish_count", "days.1.dish_ids"))
    expect(
      await within(tuesday).findByText(hu.errors["canteen.dish_count"])
    ).toBeInTheDocument()
    expect(screen.queryByText(/^A mentés nem sikerült\./)).toBeNull()
    logged()
  })

  it("reads the week again after a save that a changed week refused, and says why above the stored week", async () => {
    const logged = expectRejections("errors.record_changed")
    const weeks = { ...WEEKS }
    const stored: CanteenWeekResponse = {
      ...W53,
      weekdays: W53.weekdays.with(0, {
        date: "2026-12-28",
        weekday: "monday",
        day: {
          ...MONDAY,
          dishes: [
            { id: 14, name: "Húsleves", course: "soup" },
            { id: 15, name: "Túrós csusza", course: "main_dish" },
          ],
          dish_ids: [14, 15],
          version: "2026-12-21T10:00:00Z",
        },
      }),
    }
    const { saves, requests } = mountWeeks({
      at: "/admin/canteen_weeks/2026/53",
      access: EDITOR_ACCESS,
      weeks,
      save: (_, count) => {
        if (count > 0) {
          return Response.json(stored)
        }
        // Monday was saved elsewhere meanwhile.
        weeks[W53_PATH] = stored
        return refusal(409, "record_changed", null)
      },
    })
    const tuesday = await rowGroup("2026. 12. 29.")
    await choose(tuesday, 0, "Zöldborsóleves")
    await choose(tuesday, 1, "Rakott krumpli")
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    // The code's own message, then what the week adds (ADR 0064 §5).
    const notice = await screen.findByRole("alert")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(notice).toHaveTextContent(texts.changed)
    // The stored week replaced what was typed.
    const monday = await rowGroup("2026. 12. 28.")
    await waitFor(() => {
      expect(slotDish(monday, 0)).toBe("Húsleves")
    })
    expect(slotDish(monday, 1)).toBe("Túrós csusza")
    const after = await rowGroup("2026. 12. 29.")
    expect(slotDish(after, 0)).toBeUndefined()
    // The first reading, the refused save and the reading after it.
    expect(requests()).toEqual([W53_PATH, W53_PATH, W53_PATH])
    // The next save states Monday's stored version, and the notice goes.
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    expect(await screen.findByText(texts.saved)).toBeInTheDocument()
    expect(screen.queryByText(texts.changed)).toBeNull()
    expect(screen.queryByText(hu.errors.record_changed)).toBeNull()
    expect(saves[1]).toEqual({
      days: W53_AS_LOADED.days.with(0, {
        date: "2026-12-28",
        loaded: { id: 7, version: "2026-12-21T10:00:00Z" },
        dish_ids: [14, 15, null],
      }),
    })
    logged()
  })
})
