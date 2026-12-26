/**
 * The dashboard over a `fetch` stub that answers `GET /api/admin/dashboard`:
 * what each answer shows, the links of the drafts, the tables that are the
 * charts, and the failures. Which account gets which section is the server's
 * (`tests/requests/admin_dashboard.rs`); the whole admin with the real server
 * is `e2e/dashboard.spec.ts`.
 */
import { QueryClient } from "@tanstack/react-query"
import {
  act,
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { CoreAdminContext, TestMemoryRouter } from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { CanteenCoverageResponse } from "@/bindings/CanteenCoverageResponse"
import type { DashboardResponse } from "@/bindings/DashboardResponse"
import type { EditsPerUserResponse } from "@/bindings/EditsPerUserResponse"
import type { MediaMeasurementResponse } from "@/bindings/MediaMeasurementResponse"
import type { MostReadResponse } from "@/bindings/MostReadResponse"
import type { PostStatisticsResponse } from "@/bindings/PostStatisticsResponse"
import type { WaitingDraftsResponse } from "@/bindings/WaitingDraftsResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { ADMIN_BASENAME } from "@/router"

import { Dashboard } from "./Dashboard"

/** Two of three waiting drafts, one of them without an author. */
const DRAFTS: WaitingDraftsResponse = {
  total: 3,
  oldest: [
    {
      id: 4,
      title: "Készülő próbahír",
      author_name: null,
      created_at: "2026-11-02T08:05:00Z",
    },
    {
      id: 9,
      title: "Keltezetlen próbahír",
      author_name: "Olló szakkör",
      created_at: "2026-11-03T09:00:00Z",
    },
  ],
}

/** Two months of posts, with one more author and two more labels. */
const STATISTICS: PostStatisticsResponse = {
  months: [
    { month: "2026-12-01", posts: 1 },
    { month: "2026-11-01", posts: 4 },
  ],
  authors: {
    rows: [
      { id: 7, name: "Olló szakkör", posts: 3 },
      { id: 8, name: "Őz szakkör", posts: 2 },
    ],
    others: 1,
  },
  labels: { rows: [{ id: 1, name: "Hírek", posts: 5 }], others: 2 },
}

/** The fortnight around a new year, with missing days in the last ISO week of
 * 2026 and in the first of 2027. */
const COVERAGE: CanteenCoverageResponse = {
  first: "2026-12-26",
  last: "2027-01-08",
  weeks: [
    {
      week: { iso_year: 2026, iso_week: 53 },
      days: ["2026-12-31", "2027-01-01"],
    },
    { week: { iso_year: 2027, iso_week: 1 }, days: ["2027-01-04"] },
  ],
}

/** Records that were read, one of them only before the last 7 days. */
const READS: MostReadResponse = {
  last_7_days: [{ id: 4, title: "Nyílt nap", reads: 3 }],
  last_30_days: [
    { id: 9, title: "Szalagavató", reads: 12_345 },
    { id: 4, title: "Nyílt nap", reads: 2469 },
  ],
}

/** Two people with edits, the second one's account out of use, and two more. */
const EDITS: EditsPerUserResponse = {
  rows: [
    {
      id: 3,
      name: "Minta Mária",
      active: true,
      last_90_days: 20,
      last_30_days: 0,
    },
    {
      id: 8,
      name: "Próba Péter",
      active: false,
      last_90_days: 5,
      last_30_days: 5,
    },
  ],
  others: 2,
}

/** What a scan of the uploads volume measured, a folder that the admin does
 * not know among them. */
const MEASUREMENT: MediaMeasurementResponse = {
  measured_at: "2026-12-24T02:30:00Z",
  total_bytes: 1_879_048_192,
  total_files: 6215,
  places: [
    { kind: "folder", name: "posts_images", bytes: 1_342_177_280, files: 5631 },
    { kind: "folder", name: "uploads", bytes: 536_870_912, files: 515 },
    { kind: "folder", name: "régi_képek", bytes: 0, files: 0 },
    { kind: "root", name: "", bytes: 512, files: 1 },
    { kind: "trash", name: "", bytes: 13_421_773, files: 68 },
  ],
  other_folders: 2,
}

/**
 * A JSON answer.
 *
 * @param status - its status.
 * @param body - its body.
 * @returns the answer.
 */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  })
}

/**
 * Renders the dashboard over `answers`.
 *
 * @param answers - what the requests answer in turn; the last one goes on
 *   answering. A function makes the answer itself: it may throw, or hold the
 *   answer back.
 * @returns the `fetch` stub.
 */
function mountDashboard(
  ...answers: (DashboardResponse | (() => Response | Promise<Response>))[]
) {
  let next = 0
  const fetch = vi.fn<typeof globalThis.fetch>(async () => {
    const answer = answers[Math.min(next, answers.length - 1)]
    next += 1
    return typeof answer === "function" ? answer() : json(200, answer)
  })
  render(
    <TestMemoryRouter initialEntries={[ADMIN_BASENAME]}>
      <CoreAdminContext
        basename={ADMIN_BASENAME}
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: createResourceHandlers(),
          fetch,
          sessionExpiry: createSessionExpiry(),
        })}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={new QueryClient()}
      >
        <Dashboard />
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  return fetch
}

/**
 * The rows of a table of bars, as a screen reader gives them.
 *
 * @param name - the table's title.
 * @returns each row's header with its number.
 */
function tableRows(name: string): string[] {
  const table = screen.getByRole("table", { name })
  return within(table)
    .getAllByRole<HTMLTableRowElement>("row")
    .map((row) => [...row.cells].map((cell) => cell.textContent).join(": "))
}

/**
 * The lengths of a table's bars.
 *
 * @param name - the table's title.
 * @returns the bars' CSS widths, in the rows' order.
 */
function bars(name: string): string[] {
  const table = screen.getByRole("table", { name })
  return within(table)
    .getAllByTestId("bar")
    .map((bar) => bar.style.width)
}

describe("the dashboard", () => {
  it("greets the account while the figures load, and asks once", async () => {
    const fetch = mountDashboard({ waiting_drafts: DRAFTS })
    expect(
      screen.getByRole("heading", {
        level: 1,
        name: "Üdv a Verseghy-adminban!",
      })
    ).toBeInTheDocument()
    expect(screen.queryByTestId("waiting-drafts")).not.toBeInTheDocument()
    await screen.findByTestId("waiting-drafts")
    expect(fetch.mock.calls.map(([url]) => url)).toEqual([
      "/api/admin/dashboard",
    ])
  })

  it("keeps the greeting and shows nothing else to an account without a section", async () => {
    const fetch = mountDashboard({})
    const dashboard = screen.getByTestId("dashboard")
    await vi.waitFor(() => {
      expect(dashboard).toHaveTextContent(
        /^Üdv a Verseghy-adminban!A menüben azt találod, amihez jogosultságod van\.$/
      )
    })
    expect(fetch).toHaveBeenCalledTimes(1)
    expect(screen.queryByRole("heading", { level: 2 })).not.toBeInTheDocument()
  })

  it("lists the oldest waiting drafts with their number, each linked to its edit page", async () => {
    mountDashboard({ waiting_drafts: DRAFTS })
    const card = within(await screen.findByTestId("waiting-drafts"))
    expect(
      card.getByRole("heading", { name: "Közzétételre váró piszkozatok" })
    ).toBeInTheDocument()
    expect(card.getByText("3 piszkozat, a legrégebbi elöl")).toBeInTheDocument()
    expect(
      card.getAllByRole("listitem").map((item) => item.textContent)
    ).toEqual([
      "Készülő próbahírLétrehozva: 2026. 11. 02. 09:05",
      "Keltezetlen próbahírOlló szakkör · Létrehozva: 2026. 11. 03. 10:00",
    ])
    expect(
      card.getByRole("link", { name: "Készülő próbahír" })
    ).toHaveAttribute("href", "/admin/posts/4")
    // The list's own filter of the drafts.
    const all = card.getByRole("link", { name: "Az összes piszkozat" })
    const address = new URL(
      all.getAttribute("href") ?? "",
      "https://backend3.example"
    )
    expect(address.pathname).toBe("/admin/posts")
    expect(address.searchParams.get("filter")).toBe('{"published":false}')
    expect(screen.queryByTestId("post-statistics")).not.toBeInTheDocument()
    expect(
      screen.getByText("Az adatok néhány percesek is lehetnek.")
    ).toBeInTheDocument()
  })

  it("says so when no draft waits", async () => {
    mountDashboard({ waiting_drafts: { total: 0, oldest: [] } })
    const card = within(await screen.findByTestId("waiting-drafts"))
    expect(
      card.getByText("Most egy piszkozat sem vár közzétételre.")
    ).toBeInTheDocument()
    expect(card.queryByRole("link")).not.toBeInTheDocument()
    expect(card.queryByRole("list")).not.toBeInTheDocument()
  })

  it("shows the published posts by month, author and label as tables of bars", async () => {
    mountDashboard({ post_statistics: STATISTICS })
    const card = within(await screen.findByTestId("post-statistics"))
    expect(
      card.getByText("Az utolsó 2 hónapban, a bejegyzések dátuma szerint")
    ).toBeInTheDocument()
    expect(tableRows("Havonta")).toEqual([
      "Hónap: Bejegyzések száma",
      "2026. december: 1",
      "2026. november: 4",
    ])
    expect(bars("Havonta")).toEqual(["25%", "100%"])
    expect(tableRows("Szerzőnként")).toEqual([
      "Szerző: Bejegyzések száma",
      "Olló szakkör: 3",
      "Őz szakkör: 2",
    ])
    expect(card.getByText("És még 1 szerző")).toBeInTheDocument()
    expect(tableRows("Címkénként")).toEqual([
      "Címke: Bejegyzések száma",
      "Hírek: 5",
    ])
    expect(card.getByText("És még 2 címke")).toBeInTheDocument()
    expect(screen.queryByTestId("waiting-drafts")).not.toBeInTheDocument()
  })

  it("names no others when there are none, and says so when no post has a label", async () => {
    mountDashboard({
      post_statistics: {
        ...STATISTICS,
        authors: { ...STATISTICS.authors, others: 0 },
        labels: { rows: [], others: 0 },
      },
    })
    const card = within(await screen.findByTestId("post-statistics"))
    expect(
      card.getByText("Ezeken a bejegyzéseken nincs címke.")
    ).toBeInTheDocument()
    expect(card.getAllByRole("table")).toHaveLength(2)
    expect(card.queryByText(/És még/)).not.toBeInTheDocument()
  })

  it("says so in place of empty tables when no month has a post", async () => {
    mountDashboard({
      post_statistics: {
        months: STATISTICS.months.map(({ month }) => ({ month, posts: 0 })),
        authors: { rows: [], others: 0 },
        labels: { rows: [], others: 0 },
      },
    })
    const card = within(await screen.findByTestId("post-statistics"))
    expect(
      card.getByText("Az utolsó 2 hónapban nem volt közzétett bejegyzés.")
    ).toBeInTheDocument()
    expect(card.queryByRole("table")).not.toBeInTheDocument()
  })

  it("lists the weekdays without a menu by week, each week linked to its page", async () => {
    mountDashboard({ canteen_coverage: COVERAGE })
    const card = within(await screen.findByTestId("canteen-coverage"))
    expect(
      card.getByRole("heading", { name: "Hétköznapok étlap nélkül" })
    ).toBeInTheDocument()
    expect(
      card.getByText(
        "3 hétköznapon nincs étlap (2026. 12. 26. – 2027. 01. 08.)."
      )
    ).toBeInTheDocument()
    expect(
      card.getByText(
        "A tanítási szünet napjai is itt vannak, mert az admin nem tudja, mikor van szünet."
      )
    ).toBeInTheDocument()
    // The new year's Friday is of the last ISO week of the old one.
    const links = card.getAllByRole("link")
    expect(
      links.map((link) => [link.textContent, link.getAttribute("href")])
    ).toEqual([
      ["2026. 53. hét", "/admin/canteen_weeks/2026/53"],
      ["2027. 1. hét", "/admin/canteen_weeks/2027/1"],
    ])
    const days = links.map((link) =>
      within(link.closest("li") ?? link)
        .getAllByRole("listitem")
        .map((day) => day.textContent)
    )
    expect(days).toEqual([
      ["Csütörtök, dec. 31.", "Péntek, jan. 1."],
      ["Hétfő, jan. 4."],
    ])
  })

  it("says so when every weekday has its menu", async () => {
    mountDashboard({ canteen_coverage: { ...COVERAGE, weeks: [] } })
    const card = within(await screen.findByTestId("canteen-coverage"))
    expect(
      card.getByText(
        "Minden hétköznapra van étlap (2026. 12. 26. – 2027. 01. 08.)."
      )
    ).toBeInTheDocument()
    expect(card.queryByRole("list")).not.toBeInTheDocument()
    expect(card.queryByRole("link")).not.toBeInTheDocument()
    expect(card.queryByText(/szünet/)).not.toBeInTheDocument()
  })

  it.each([
    [
      "most-read-posts",
      { most_read_posts: READS },
      "Legolvasottabb bejegyzések",
      "Bejegyzés",
      "/admin/posts",
    ],
    [
      "most-read-pages",
      { most_read_pages: READS },
      "Legolvasottabb oldalak",
      "Oldal",
      "/admin/pages",
    ],
  ])(
    "shows the %s of 7 and of 30 days as API reads, each linked to its edit page",
    async (testId, answer, title, header, path) => {
      mountDashboard(answer)
      const card = within(await screen.findByTestId(testId))
      expect(card.getByRole("heading", { name: title })).toBeInTheDocument()
      expect(
        card.getByText(
          "API-olvasások: egy megnyitás többször is számíthat, és a keresőrobotok is olvasnak, ezért a számok csak egymáshoz mérve mondanak valamit, a látogatók számát nem mutatják."
        )
      ).toBeInTheDocument()
      expect(tableRows("Utolsó 7 nap")).toEqual([
        `${header}: API-olvasások`,
        "Nyílt nap: 3",
      ])
      expect(tableRows("Utolsó 30 nap")).toEqual([
        `${header}: API-olvasások`,
        "Szalagavató: 12\u00a0345",
        "Nyílt nap: 2469",
      ])
      expect(bars("Utolsó 30 nap")).toEqual(["100%", "20%"])
      expect(
        card
          .getAllByRole("link")
          .map((link) => [link.textContent, link.getAttribute("href")])
      ).toEqual([
        ["Nyílt nap", `${path}/4`],
        ["Szalagavató", `${path}/9`],
        ["Nyílt nap", `${path}/4`],
      ])
      // One of the two cards, never the other one's records.
      expect(screen.getAllByRole("heading", { level: 2 })).toHaveLength(1)
    }
  )

  it("says so for the days without a read", async () => {
    mountDashboard({
      most_read_posts: { ...READS, last_7_days: [] },
      most_read_pages: { last_7_days: [], last_30_days: [] },
    })
    const posts = within(await screen.findByTestId("most-read-posts"))
    expect(
      posts.getByText("Az utolsó 7 napban nem volt API-olvasás.")
    ).toBeInTheDocument()
    expect(posts.getAllByRole("table")).toHaveLength(1)
    const pages = within(screen.getByTestId("most-read-pages"))
    expect(
      pages.getByText("Az utolsó 30 napban nem volt API-olvasás.")
    ).toBeInTheDocument()
    expect(pages.queryByRole("table")).not.toBeInTheDocument()
    expect(pages.queryByText(/keresőrobotok/)).not.toBeInTheDocument()
  })

  it("shows the edits per user, each name linked to that person's activity log", async () => {
    mountDashboard({ edits_per_user: EDITS })
    const card = within(await screen.findByTestId("edits-per-user"))
    expect(
      card.getByRole("heading", { name: "Szerkesztések" })
    ).toBeInTheDocument()
    expect(
      card.getByText(
        "Egy mentés vagy más művelet egy szerkesztés, a vele együtt feltöltött képek nem számítanak külön. A bejelentkezés, a felhasználók kezelése és a médiatár használata nem számít bele."
      )
    ).toBeInTheDocument()
    expect(tableRows("Felhasználónként")).toEqual([
      "Felhasználó: Utolsó 90 nap: Utolsó 30 nap",
      "Minta Mária: 20: 0",
      "Próba Péter (inaktív): 5: 5",
    ])
    // The two columns are both numbers of edits, so everybody sees what each
    // is; the bars are those of the 90 days, which the order goes by.
    expect(
      card.getByRole("columnheader", { name: "Utolsó 90 nap" }).closest("thead")
    ).not.toHaveClass("sr-only")
    expect(bars("Felhasználónként")).toEqual(["100%", "25%"])
    expect(card.getByText("És még 2 felhasználó")).toBeInTheDocument()
    const addresses = card
      .getAllByRole("link")
      .map((link) => new URL(link.getAttribute("href") ?? "", "https://a.test"))
    expect(addresses.map(({ pathname }) => pathname)).toEqual([
      "/admin/activity",
      "/admin/activity",
    ])
    // The filter's choices are texts.
    expect(
      addresses.map(({ searchParams }) => searchParams.get("filter"))
    ).toEqual(['{"actor":"3"}', '{"actor":"8"}'])
  })

  it("says so when nobody edited, and names no others when there are none", async () => {
    mountDashboard(
      { edits_per_user: { rows: [], others: 0 } },
      { edits_per_user: { ...EDITS, others: 0 } }
    )
    const card = within(await screen.findByTestId("edits-per-user"))
    expect(
      card.getByText("Az utolsó 90 napban nem volt szerkesztés.")
    ).toBeInTheDocument()
    expect(card.queryByRole("table")).not.toBeInTheDocument()
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    await card.findByRole("table")
    expect(card.queryByText(/És még/)).not.toBeInTheDocument()
  })

  it("shows a title and a name with HTML as they were typed", async () => {
    const typed = '<img src="x" onerror="alert(1)"> &amp; <b>nap</b>'
    mountDashboard({
      most_read_posts: {
        last_7_days: [],
        last_30_days: [{ id: 4, title: typed, reads: 3 }],
      },
      edits_per_user: { rows: [{ ...EDITS.rows[0], name: typed }], others: 0 },
    })
    const posts = await screen.findByTestId("most-read-posts")
    const edits = screen.getByTestId("edits-per-user")
    for (const card of [posts, edits]) {
      expect(
        within(card).getByRole("link", { name: typed })
      ).toBeInTheDocument()
      expect(card.querySelector("img, b")).toBeNull()
    }
  })

  it("has the sections in the order of the page", async () => {
    mountDashboard({
      media_storage: { measurement: MEASUREMENT, failed_at: null },
      edits_per_user: EDITS,
      most_read_pages: READS,
      most_read_posts: READS,
      post_statistics: STATISTICS,
      canteen_coverage: COVERAGE,
      waiting_drafts: DRAFTS,
    })
    await screen.findByTestId("waiting-drafts")
    expect(
      screen
        .getAllByRole("heading", { level: 2 })
        .map((heading) => heading.textContent)
    ).toEqual([
      "Közzétételre váró piszkozatok",
      "Hétköznapok étlap nélkül",
      "Közzétett bejegyzések",
      "Legolvasottabb bejegyzések",
      "Legolvasottabb oldalak",
      "Szerkesztések",
      "A feltöltött fájlok mérete",
    ])
  })

  it("shows what the uploaded files take, in total and by folder", async () => {
    mountDashboard({
      media_storage: { measurement: MEASUREMENT, failed_at: null },
    })
    const card = within(await screen.findByTestId("media-storage"))
    expect(
      card.getByRole("heading", { name: "A feltöltött fájlok mérete" })
    ).toBeInTheDocument()
    expect(card.getByText("Összesen 1,8 GB, 6215 fájl")).toBeInTheDocument()
    expect(card.getByText("Mérés: 2026. 12. 24. 03:30")).toBeInTheDocument()
    // A folder that the admin does not know has its own name.
    expect(tableRows("Mappánként")).toEqual([
      "Mappa: Méret: Fájlok száma",
      "Bejegyzések képei: 1,3 GB: 5631 fájl",
      "Médiatár: 512 MB: 515 fájl",
      "régi_képek: 0 B: 0 fájl",
      "Mappán kívüli fájlok: 512 B: 1 fájl",
      "A médiatár lomtára: 12,8 MB: 68 fájl",
    ])
    expect(bars("Mappánként").slice(0, 3)).toEqual(["100%", "40%", "0%"])
    expect(card.getByText("És még 2 mappa")).toBeInTheDocument()
    expect(card.queryByText(/nem sikerült/)).not.toBeInTheDocument()
    // The card has its own time; the line is about the other figures.
    expect(
      screen.queryByText("Az adatok néhány percesek is lehetnek.")
    ).not.toBeInTheDocument()
  })

  it.each([
    ["waiting-drafts", { waiting_drafts: DRAFTS }],
    ["canteen-coverage", { canteen_coverage: COVERAGE }],
    ["post-statistics", { post_statistics: STATISTICS }],
    ["most-read-posts", { most_read_posts: READS }],
    ["most-read-pages", { most_read_pages: READS }],
    ["edits-per-user", { edits_per_user: EDITS }],
  ])(
    "has the line on the age of the figures between %s and the uploaded files",
    async (testId, counted) => {
      mountDashboard({
        ...counted,
        media_storage: { measurement: MEASUREMENT, failed_at: null },
      })
      const storage = await screen.findByTestId("media-storage")
      const line = screen.getByText("Az adatok néhány percesek is lehetnek.")
      const following = Node.DOCUMENT_POSITION_FOLLOWING
      expect(screen.getByTestId(testId).compareDocumentPosition(line)).toBe(
        following
      )
      expect(line.compareDocumentPosition(storage)).toBe(following)
    }
  )

  it("writes a large number of files with its thousands apart", async () => {
    const [place] = MEASUREMENT.places
    mountDashboard({
      media_storage: {
        measurement: {
          ...MEASUREMENT,
          total_files: 12_345,
          places: [{ ...place, files: 10_987 }],
        },
        failed_at: null,
      },
    })
    const card = within(await screen.findByTestId("media-storage"))
    // The space within a number is one that breaks no line; the query reads
    // every white space as a plain one, the cells' text does not.
    expect(card.getByText("Összesen 1,8 GB, 12 345 fájl")).toBeInTheDocument()
    expect(tableRows("Mappánként")[1]).toBe(
      "Bejegyzések képei: 1,3 GB: 10\u00a0987 fájl"
    )
  })

  it("keeps the figures and says so when a later measurement failed", async () => {
    mountDashboard({
      media_storage: {
        measurement: { ...MEASUREMENT, other_folders: 0 },
        failed_at: "2026-12-25T02:30:00Z",
      },
    })
    const card = within(await screen.findByTestId("media-storage"))
    expect(
      card.getByText(
        "A legutóbbi mérés (2026. 12. 25. 03:30) nem sikerült, ezért az adatok régebbiek."
      )
    ).toBeInTheDocument()
    expect(card.getByText("Mérés: 2026. 12. 24. 03:30")).toBeInTheDocument()
    expect(tableRows("Mappánként")).toHaveLength(6)
    expect(card.queryByText(/És még/)).not.toBeInTheDocument()
  })

  it.each([
    [
      "no scan has run yet",
      null,
      "Még nincs adat. A szerver naponta egyszer méri meg a fájlokat.",
    ],
    [
      "the first scan failed",
      "2026-12-25T02:30:00Z",
      "Még nincs adat, mert a legutóbbi mérés (2026. 12. 25. 03:30) nem sikerült. A szerver naponta egyszer méri meg a fájlokat.",
    ],
  ])(
    "has a sentence in place of the figures while %s",
    async (_when, failed_at, sentence) => {
      mountDashboard({ media_storage: { measurement: null, failed_at } })
      const card = within(await screen.findByTestId("media-storage"))
      expect(card.getByText(sentence)).toBeInTheDocument()
      expect(card.queryByRole("table")).not.toBeInTheDocument()
      expect(card.queryByText(/Összesen|Mérés:/)).not.toBeInTheDocument()
    }
  )

  it.each([
    [
      "a refusal",
      () =>
        json(500, {
          error: "internal_server_error",
          description: "Internal Server Error",
        }),
    ],
    [
      "a network that is down",
      () => {
        throw new TypeError("Failed to fetch")
      },
    ],
  ])(
    "keeps the greeting after %s and reads again on „Frissítés”",
    async (_what, failure) => {
      // The rejection is logged, as in a browser.
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const fetch = mountDashboard(failure, { waiting_drafts: DRAFTS })
      const alert = await screen.findByRole("alert")
      expect(alert).toHaveTextContent(
        /^Hiba a szerverrel való kommunikációbanFrissítés$/
      )
      expect(
        screen.getByRole("heading", {
          level: 1,
          name: "Üdv a Verseghy-adminban!",
        })
      ).toBeInTheDocument()
      expect(fetch).toHaveBeenCalledTimes(1)
      await userEvent.click(
        within(alert).getByRole("button", { name: "Frissítés" })
      )
      await screen.findByTestId("waiting-drafts")
      expect(screen.queryByRole("alert")).not.toBeInTheDocument()
      expect(fetch).toHaveBeenCalledTimes(2)
    }
  )

  it("keeps the figures read before under the alert of a failed later read", async () => {
    // The rejection is logged, as in a browser.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    let answer: (response: Response) => void = () => undefined
    const fetch = mountDashboard(
      { waiting_drafts: DRAFTS },
      () => {
        throw new TypeError("Failed to fetch")
      },
      () =>
        new Promise((resolve) => {
          answer = resolve
        })
    )
    const drafts = await screen.findByTestId("waiting-drafts")
    // react-query's sign that the window has the focus again.
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(
      /^Hiba a szerverrel való kommunikációbanFrissítés$/
    )
    expect(drafts).toBeInTheDocument()
    expect(
      alert.compareDocumentPosition(drafts) & Node.DOCUMENT_POSITION_FOLLOWING
    ).not.toBe(0)
    const again = within(alert).getByRole("button", { name: "Frissítés" })
    expect(again).toBeEnabled()
    await userEvent.click(again)
    // The failure stays until the answer, so the button says that it reads.
    expect(again).toBeDisabled()
    expect(drafts).toBeInTheDocument()
    answer(json(200, { waiting_drafts: { total: 0, oldest: [] } }))
    await waitFor(() => {
      expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    })
    expect(
      within(drafts).getByText("Most egy piszkozat sem vár közzétételre.")
    ).toBeInTheDocument()
    expect(fetch).toHaveBeenCalledTimes(3)
  })

  it("cancels its read when the page closes", async () => {
    // Without the signal, a read that met an ended session would go on asking
    // for a sign-in after its page has gone (src/auth/session-expiry.ts).
    const fetch = mountDashboard(() => new Promise(() => undefined))
    await waitFor(() => {
      expect(fetch).toHaveBeenCalledTimes(1)
    })
    const signal = fetch.mock.calls[0][1]?.signal
    expect(signal?.aborted).toBe(false)
    cleanup()
    expect(signal?.aborted).toBe(true)
  })
})
