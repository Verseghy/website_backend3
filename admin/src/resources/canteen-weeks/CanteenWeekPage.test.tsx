/**
 * The canteen's week view „Heti étlap” (ADR 0018 §4.2) mounted as `main.tsx`
 * mounts the admin, over one `fetch` stub that plays `/api/admin/auth/me`,
 * `/api/admin/canteen-weeks/defaults` and the weeks of
 * `/api/admin/canteen-weeks/{isoYear}/{isoWeek}`. Which days a week holds is
 * the server's (`tests/requests/admin_canteen_weeks.rs`, and
 * `e2e/canteen-weeks.spec.ts` against backend3); these tests check what the
 * screen shows, where its buttons and links lead, and what it asks for. The
 * test setup fails a test on a missing Hungarian key. Every day is invented.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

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

/** The secretary's access to the canteen's screens. */
const CANTEEN_ACCESS: MeResponse["access"] = {
  canteen_weeks: ["list"],
  canteen_days: ["list", "show", "create", "edit", "history"],
  dishes: ["list", "show", "create", "edit", "history"],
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
}

/**
 * Mounts the admin at `at`, signed in with `access`.
 *
 * @param options - see {@link MountOptions}.
 * @returns the week view's requests sent so far, and the memory router.
 */
function mountWeeks({
  at = "/admin/canteen_weeks",
  access,
  failures = 0,
  defaultsFailures = 0,
}: MountOptions = {}) {
  let failing = failures
  let failingDefaults = defaultsFailures
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    if (pathname === "/api/admin/auth/me") {
      return Response.json(me(access))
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
    const week = WEEKS[pathname]
    if (week !== undefined) {
      return Response.json(week)
    }
    if (pathname.startsWith("/api/admin/canteen-weeks/")) {
      return Response.json(NOT_FOUND, { status: 404 })
    }
    throw new Error(`unexpected request: ${pathname}`)
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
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
        queryClient={new QueryClient()}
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
  return { requests, router }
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
