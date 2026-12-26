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
import type { DashboardResponse } from "@/bindings/DashboardResponse"
import type { MediaMeasurementResponse } from "@/bindings/MediaMeasurementResponse"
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
    // The card has its own time; the line is about the posts' figures.
    expect(
      screen.queryByText("Az adatok néhány percesek is lehetnek.")
    ).not.toBeInTheDocument()
  })

  it.each([
    ["waiting-drafts", { waiting_drafts: DRAFTS }],
    ["post-statistics", { post_statistics: STATISTICS }],
  ])(
    "has the line on the posts' figures between %s and the uploaded files",
    async (testId, posts) => {
      mountDashboard({
        ...posts,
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
