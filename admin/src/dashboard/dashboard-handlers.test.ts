// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { DashboardResponse } from "@/bindings/DashboardResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { UnreadableAnswerError } from "@/data-provider/list-handlers"

import {
  DASHBOARD,
  createDashboardHandlers,
  parseDashboard,
} from "./dashboard-handlers"

/** A draft without an author, as the server sends it. */
const DRAFT = {
  id: 4,
  title: "Készülő próbahír",
  author_name: null,
  created_at: "2026-11-02T08:00:00Z",
}

/** An answer with every section. */
const ALL: DashboardResponse = {
  waiting_drafts: {
    total: 12,
    oldest: [DRAFT, { ...DRAFT, id: 5, author_name: "Olló szakkör" }],
  },
  canteen_coverage: {
    first: "2026-12-26",
    last: "2027-01-08",
    weeks: [
      {
        week: { iso_year: 2026, iso_week: 53 },
        days: ["2026-12-31", "2027-01-01"],
      },
    ],
  },
  post_statistics: {
    months: [
      { month: "2026-12-01", posts: 3 },
      { month: "2026-11-01", posts: 0 },
    ],
    authors: { rows: [{ id: 7, name: "Olló szakkör", posts: 3 }], others: 2 },
    labels: { rows: [], others: 0 },
  },
  most_read_posts: {
    last_7_days: [{ id: 4, title: "Nyílt nap", reads: 3 }],
    last_30_days: [
      { id: 4, title: "Nyílt nap", reads: 40 },
      { id: 9, title: "Szalagavató", reads: 12 },
    ],
  },
  most_read_pages: {
    last_7_days: [],
    last_30_days: [{ id: 2, title: "Rólunk", reads: 8 }],
  },
  edits_per_user: {
    rows: [
      {
        id: 3,
        name: "Minta Mária",
        active: true,
        last_90_days: 12,
        last_30_days: 0,
      },
    ],
    others: 2,
  },
  media_storage: {
    measurement: {
      measured_at: "2026-12-24T02:30:00Z",
      total_bytes: 714,
      total_files: 5,
      places: [
        { kind: "folder", name: "uploads", bytes: 700, files: 3 },
        { kind: "root", name: "", bytes: 5, files: 1 },
        { kind: "trash", name: "", bytes: 9, files: 1 },
      ],
      other_folders: 0,
    },
    failed_at: "2026-12-25T02:30:00Z",
  },
}

/** A usable section of the waiting drafts with some members replaced. */
function drafts(changed: Record<string, unknown>) {
  return { waiting_drafts: { ...ALL.waiting_drafts, ...changed } }
}

/** A usable section of the statistics with some members replaced. */
function statistics(changed: Record<string, unknown>) {
  return { post_statistics: { ...ALL.post_statistics, ...changed } }
}

/** A usable canteen coverage with some members replaced. */
function coverage(changed: Record<string, unknown>) {
  return { canteen_coverage: { ...ALL.canteen_coverage, ...changed } }
}

/** A usable canteen coverage of one week with some members replaced. */
function week(changed: Record<string, unknown>) {
  const first = ALL.canteen_coverage?.weeks[0]
  return coverage({ weeks: [{ ...first, ...changed }] })
}

/** A usable section of the edits with some members of its row replaced. */
function person(changed: Record<string, unknown>) {
  const row = { ...ALL.edits_per_user?.rows[0], ...changed }
  return { edits_per_user: { rows: [row], others: 0 } }
}

/** The most-read posts with one record, some members of it replaced. */
function read(changed: Record<string, unknown>) {
  const record = { id: 4, title: "Nyílt nap", reads: 3, ...changed }
  return { most_read_posts: { last_7_days: [], last_30_days: [record] } }
}

/** A usable measurement of the media storage with some members replaced. */
function measured(changed: Record<string, unknown>) {
  const measurement = { ...ALL.media_storage?.measurement, ...changed }
  return { media_storage: { measurement, failed_at: null } }
}

/** A usable measurement of one place with some members replaced. */
function place(changed: Record<string, unknown>) {
  const uploads = { kind: "folder", name: "uploads", bytes: 700, files: 3 }
  return measured({ places: [{ ...uploads, ...changed }] })
}

describe("parseDashboard", () => {
  it("reads the sections that are there, and only those", () => {
    const each = Object.entries(ALL).map(([name, section]) => ({
      [name]: section,
    }))
    expect(each).toHaveLength(7)
    for (const answer of [{}, ...each, ALL] as DashboardResponse[]) {
      expect(parseDashboard(answer)).toEqual(answer)
      expect(Object.keys(parseDashboard(answer) ?? {})).toEqual(
        Object.keys(answer)
      )
    }
  })

  it.each([
    ["before the first scan", null, null],
    ["after a first scan that failed", null, "2026-12-25T02:30:00Z"],
    [
      "after a scan that succeeded",
      ALL.media_storage?.measurement ?? null,
      null,
    ],
  ])("reads the media storage %s", (_when, measurement, failed_at) => {
    const answer = { media_storage: { measurement, failed_at } }
    expect(parseDashboard(answer)).toEqual(answer)
  })

  it("leaves out what the binding does not have, such as a newer server's section", () => {
    expect(
      parseDashboard({
        later_section: { total: 1 },
        waiting_drafts: {
          total: 1,
          oldest: [{ ...DRAFT, color: "#1E88E5" }],
          newest: [],
        },
      })
    ).toEqual({ waiting_drafts: { total: 1, oldest: [DRAFT] } })
  })

  it.each([
    ["no object", null],
    ["a list", []],
    ["a section that is null", { waiting_drafts: null }],
    ["statistics that are null", { post_statistics: null }],
    ["a total as text", drafts({ total: "12" })],
    ["a total below the drafts that it names", drafts({ total: 1 })],
    ["no list of drafts", drafts({ oldest: undefined })],
    ["a draft that is no object", drafts({ oldest: [4] })],
    ["a draft without an id", drafts({ oldest: [{ ...DRAFT, id: 0 }] })],
    ["a title as a number", drafts({ oldest: [{ ...DRAFT, title: 4 }] })],
    [
      "an author as a number",
      drafts({ oldest: [{ ...DRAFT, author_name: 7 }] }),
    ],
    [
      "a time that is none",
      drafts({ oldest: [{ ...DRAFT, created_at: "tegnap" }] }),
    ],
    ["no months", statistics({ months: undefined })],
    ["a month that is no object", statistics({ months: ["2026-12-01"] })],
    [
      "a month that is no day of the calendar",
      statistics({ months: [{ month: "2026-13-01", posts: 1 }] }),
    ],
    [
      "a negative number of posts",
      statistics({ months: [{ month: "2026-12-01", posts: -1 }] }),
    ],
    ["authors as a list", statistics({ authors: [] })],
    [
      "a number of others that is no count",
      statistics({ labels: { rows: [], others: 0.5 } }),
    ],
    [
      "an author without a name",
      statistics({ authors: { rows: [{ id: 7, posts: 3 }], others: 0 } }),
    ],
    ["an author that is no object", statistics({ authors: { rows: [7] } })],
    [
      "a label that is no object",
      statistics({ labels: { rows: [null], others: 0 } }),
    ],
    ["a coverage that is null", { canteen_coverage: null }],
    ["a first day that is a time", coverage({ first: "2026-12-26T00:00:00Z" })],
    ["a last day of no month", coverage({ last: "2027-13-08" })],
    ["no list of weeks", coverage({ weeks: undefined })],
    ["a week that is no object", coverage({ weeks: ["2026-W53"] })],
    ["a week without its number", week({ week: { iso_year: 2026 } })],
    ["a week without its year", week({ week: { iso_week: 53 } })],
    ["a week that is a text", week({ week: "2026-W53" })],
    ["a week without a missing day", week({ days: [] })],
    ["a missing day that is no day", week({ days: ["péntek"] })],
    ["most-read posts that are null", { most_read_posts: null }],
    [
      "most-read pages without a list",
      { most_read_pages: { last_7_days: [] } },
    ],
    [
      "most-read posts without the last 7 days",
      { most_read_posts: { last_30_days: [] } },
    ],
    [
      "a most-read post that is no object",
      { most_read_posts: { last_7_days: [4], last_30_days: [] } },
    ],
    ["a most-read post without an id", read({ id: null })],
    ["a most-read post without a title", read({ title: undefined })],
    ["reads as text", read({ reads: "3" })],
    // The server sends 2^53 − 1 at most.
    ["reads that a browser cannot hold", read({ reads: 2 ** 53 })],
    ["edits that are a list", { edits_per_user: [] }],
    ["edits without their number of others", { edits_per_user: { rows: [] } }],
    ["edits without rows", { edits_per_user: { others: 0 } }],
    [
      "a person that is no object",
      { edits_per_user: { rows: [3], others: 0 } },
    ],
    ["a person without an id", person({ id: "3" })],
    ["a person without a name", person({ name: null })],
    ["a person whose account is neither", person({ active: null })],
    ["a person without the 90 days", person({ last_90_days: undefined })],
    ["a person with half an edit", person({ last_30_days: 0.5 })],
    ["a media storage that is null", { media_storage: null }],
    ["a media storage without a member", { media_storage: {} }],
    [
      "a failure that is no time",
      { media_storage: { measurement: null, failed_at: true } },
    ],
    [
      "a measurement that is no object",
      { media_storage: { measurement: 714, failed_at: null } },
    ],
    ["a measurement without a time", measured({ measured_at: null })],
    ["a total size as text", measured({ total_bytes: "714" })],
    ["a total of files below zero", measured({ total_files: -1 })],
    ["no list of places", measured({ places: {} })],
    ["no number of other folders", measured({ other_folders: undefined })],
    ["a place that is no object", measured({ places: ["uploads"] })],
    ["a place of another kind", place({ kind: "toString" })],
    ["a place without a name", place({ name: null })],
    ["a size that is no whole number", place({ bytes: 0.5 })],
    ["a number of files as text", place({ files: "3" })],
  ])("refuses %s", (_what, value) => {
    expect(parseDashboard(value)).toBeUndefined()
  })
})

/**
 * The provider with the dashboard's handler over one answer.
 *
 * @param status - the answer's status.
 * @param body - its body.
 * @returns the provider and its `fetch` stub.
 */
function providerAnswering(status: number, body: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(
    async () =>
      new Response(JSON.stringify(body), {
        status,
        headers: { "Content-Type": "application/json" },
      })
  )
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [DASHBOARD]: createDashboardHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

describe("getDashboard", () => {
  it("asks /api/admin/dashboard with the caller's signal", async () => {
    const { fetch, provider } = providerAnswering(200, ALL)
    const { signal } = new AbortController()
    await expect(provider.getDashboard(DASHBOARD, { signal })).resolves.toEqual(
      {
        data: ALL,
      }
    )
    expect(fetch).toHaveBeenCalledTimes(1)
    const [url, init] = fetch.mock.calls[0]
    expect(url).toBe("/api/admin/dashboard")
    expect(init?.signal).toBe(signal)
  })

  it("rejects an answer that it cannot read", async () => {
    const { provider } = providerAnswering(200, { waiting_drafts: 3 })
    const rejection = provider.getDashboard(DASHBOARD, {})
    await expect(rejection).rejects.toBeInstanceOf(UnreadableAnswerError)
    await expect(rejection).rejects.toMatchObject({
      url: "/api/admin/dashboard",
      status: 200,
    })
  })

  it("rejects the server's failure with the Hungarian message of every such answer", async () => {
    const { provider } = providerAnswering(500, {
      error: "internal_server_error",
      description: "Internal Server Error",
    })
    await expect(provider.getDashboard(DASHBOARD, {})).rejects.toMatchObject({
      message: "ra.notification.http_error",
      status: 500,
    })
  })
})
