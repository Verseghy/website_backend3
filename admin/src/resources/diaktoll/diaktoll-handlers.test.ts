// @vitest-environment node
/**
 * The Diáktoll issues' handlers (parity NEW-04): what they read of an
 * answer, what a save sends, and the routes they call. The rules are the
 * server's (`tests/requests/admin_diaktoll_issues_write.rs`).
 */
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { DiaktollIssueResponse } from "@/bindings/DiaktollIssueResponse"
import { createDataProvider } from "@/data-provider/data-provider"

import {
  DIAKTOLL_ISSUES_PATH,
  DIAKTOLL_ISSUES_RESOURCE,
  createDiaktollIssueHandlers,
  diaktollIssueRequest,
  parseDiaktollIssue,
} from "./diaktoll-handlers"

/** A version of an issue, as backend3 sends it (ADR 0064). */
const V = "2026-12-18T08:00:00.000001Z"

/** An invented issue with a cover. */
const ISSUE: DiaktollIssueResponse = {
  id: 7,
  title: "2021 ősz",
  date: "2021-11-15",
  pdf: "uploads/diaktoll/2021 ősz.pdf",
  pdf_src: "/storage/uploads/diaktoll/2021%20%C5%91sz.pdf",
  cover_image: "uploads/diaktoll/borito.jpg",
  cover_image_src: "/storage/uploads/diaktoll/borito.jpg",
  published: true,
  version: V,
}

/** The same issue without a cover. */
const WITHOUT_COVER: DiaktollIssueResponse = {
  ...ISSUE,
  cover_image: null,
  cover_image_src: null,
}

describe("parseDiaktollIssue", () => {
  it("reads an issue with exactly the binding's fields, with or without a cover", () => {
    expect(
      parseDiaktollIssue({ ...ISSUE, created_at: "2026-12-18T08:00:00Z" })
    ).toEqual(ISSUE)
    expect(parseDiaktollIssue(WITHOUT_COVER)).toEqual(WITHOUT_COVER)
    expect(parseDiaktollIssue({ ...ISSUE, published: false })).toEqual({
      ...ISSUE,
      published: false,
    })
    // A stored path that the library cannot address has no address.
    expect(parseDiaktollIssue({ ...ISSUE, pdf_src: null })).toEqual({
      ...ISSUE,
      pdf_src: null,
    })
  })

  it("reads when and by whom an issue of the trash was deleted", () => {
    const deleted = { at: "2026-12-18T09:00:00Z", by: { kind: "system" } }
    expect(parseDiaktollIssue({ ...ISSUE, deleted })).toEqual({
      ...ISSUE,
      deleted,
    })
  })

  it.each([
    ["no object", "szám"],
    ["null", null],
    ["an array", [7, "2021 ősz"]],
    ["an id as text", { ...ISSUE, id: "7" }],
    ["id 0", { ...ISSUE, id: 0 }],
    ["a title that is not text", { ...ISSUE, title: 7 }],
    ["no date", { ...ISSUE, date: null }],
    ["a date in the Hungarian form", { ...ISSUE, date: "2021. 11. 15." }],
    ["a day that does not exist", { ...ISSUE, date: "2021-02-30" }],
    ["an instant for a date", { ...ISSUE, date: "2021-11-14T23:00:00Z" }],
    ["no PDF", { ...ISSUE, pdf: null }],
    // The CSP lets the admin load files from its own host only.
    [
      "a PDF address on another host",
      { ...ISSUE, pdf_src: "https://example.test/storage/uploads/a.pdf" },
    ],
    [
      "a PDF address outside the library",
      { ...ISSUE, pdf_src: "/storage/posts_images/a.pdf" },
    ],
    ["a cover that is not text", { ...ISSUE, cover_image: 1 }],
    ["a cover without its address", { ...ISSUE, cover_image_src: null }],
    [
      "an address without a cover",
      { ...WITHOUT_COVER, cover_image_src: "/storage/uploads/a.jpg" },
    ],
    ["published as text", { ...ISSUE, published: "true" }],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { ...ISSUE, version: undefined }],
    ["an empty version", { ...ISSUE, version: "" }],
    ["a deletion of another shape", { ...ISSUE, deleted: true }],
  ])("refuses %s", (_what, value) => {
    expect(parseDiaktollIssue(value)).toBeUndefined()
  })
})

describe("diaktollIssueRequest", () => {
  it("takes the five writable fields as typed, and nothing else", () => {
    expect(
      diaktollIssueRequest({
        ...ISSUE,
        title: " 2021 ősz ",
        extra: 1,
      })
    ).toEqual({
      title: " 2021 ősz ",
      date: ISSUE.date,
      pdf: ISSUE.pdf,
      cover_image: ISSUE.cover_image,
      published: true,
    })
  })

  it("sends emptied fields as the server refuses them, and an emptied cover as none", () => {
    expect(
      diaktollIssueRequest({
        title: null,
        date: null,
        pdf: null,
        cover_image: null,
        published: null,
      })
    ).toEqual({
      title: "",
      date: null,
      pdf: "",
      cover_image: null,
      published: false,
    })
    expect(
      diaktollIssueRequest({ ...ISSUE, date: "", cover_image: "" })
    ).toMatchObject({ date: null, cover_image: null })
  })
})

/**
 * A data provider with the issues' handlers over a stub.
 *
 * @param answer - what the stub answers to every request.
 * @returns the provider and the stub.
 */
function providerAnswering(answer: () => Response) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () => answer())
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [DIAKTOLL_ISSUES_RESOURCE]: createDiaktollIssueHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

describe("the issues' handlers", () => {
  it("read /api/admin/diaktoll-issues for the diaktoll_issues resource", async () => {
    const { fetch, provider } = providerAnswering(() =>
      Response.json({ data: [ISSUE], total: 1 })
    )
    expect(DIAKTOLL_ISSUES_RESOURCE).toBe("diaktoll_issues")
    await expect(
      provider.getList(DIAKTOLL_ISSUES_RESOURCE, {
        pagination: { page: 1, perPage: 25 },
        sort: { field: "date", order: "DESC" },
        filter: { q: "ősz" },
      })
    ).resolves.toEqual({ data: [ISSUE], total: 1 })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${DIAKTOLL_ISSUES_PATH}?page=1&perPage=25&sort=date&order=DESC&q=%C5%91sz`
    )
  })

  it("create an issue, and edit it with its version", async () => {
    const { fetch, provider } = providerAnswering(() => Response.json(ISSUE))
    const data = { ...WITHOUT_COVER }
    await expect(
      provider.create(DIAKTOLL_ISSUES_RESOURCE, { data })
    ).resolves.toEqual({ data: ISSUE })
    await expect(
      provider.update(DIAKTOLL_ISSUES_RESOURCE, {
        id: 7,
        data: { ...ISSUE, published: false },
        previousData: ISSUE,
      })
    ).resolves.toEqual({ data: ISSUE })
    const body = {
      title: ISSUE.title,
      date: ISSUE.date,
      pdf: ISSUE.pdf,
      cover_image: null,
      published: true,
    }
    expect(
      fetch.mock.calls.map(([url, init]) => [
        init?.method,
        url,
        JSON.parse(String(init?.body)),
      ])
    ).toEqual([
      ["POST", `/api/admin${DIAKTOLL_ISSUES_PATH}`, body],
      [
        "PUT",
        `/api/admin${DIAKTOLL_ISSUES_PATH}/7`,
        {
          ...body,
          cover_image: ISSUE.cover_image,
          published: false,
          version: V,
        },
      ],
    ])
  })

  it("move an issue to the trash, back, and delete it for good", async () => {
    const { fetch, provider } = providerAnswering(() => Response.json(ISSUE))
    await expect(
      provider.delete(DIAKTOLL_ISSUES_RESOURCE, { id: 7, previousData: ISSUE })
    ).resolves.toEqual({ data: ISSUE })
    await expect(
      provider.restore(DIAKTOLL_ISSUES_RESOURCE, { id: 7 })
    ).resolves.toEqual({ data: ISSUE })
    fetch.mockImplementationOnce(
      async () => new Response(null, { status: 204 })
    )
    // The empty 204 of every purge (ADR 0011 §6): the id is the request's.
    await expect(
      provider.purge(DIAKTOLL_ISSUES_RESOURCE, { id: 7 })
    ).resolves.toEqual({ data: { id: 7 } })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", `/api/admin${DIAKTOLL_ISSUES_PATH}/7`],
      ["POST", `/api/admin${DIAKTOLL_ISSUES_PATH}/7/restore`],
      ["POST", `/api/admin${DIAKTOLL_ISSUES_PATH}/7/purge`],
    ])
  })

  it("read the revisions, one revision and the entries of an issue", async () => {
    const { fetch, provider } = providerAnswering(() =>
      Response.json({ data: [], total: 0 })
    )
    await expect(
      provider.getRevisions(DIAKTOLL_ISSUES_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    fetch.mockImplementationOnce(async () =>
      Response.json({ revision_no: 1, fields: [] })
    )
    await expect(
      provider.getRevisionFields(DIAKTOLL_ISSUES_RESOURCE, {
        id: 7,
        revisionNo: 1,
      })
    ).resolves.toEqual({ data: { revision_no: 1, fields: [] } })
    await expect(
      provider.getActivity(DIAKTOLL_ISSUES_RESOURCE, { id: 7, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    expect(fetch.mock.calls.map(([input]) => String(input))).toEqual([
      `/api/admin${DIAKTOLL_ISSUES_PATH}/7/revisions?page=1`,
      `/api/admin${DIAKTOLL_ISSUES_PATH}/7/revisions/1`,
      `/api/admin${DIAKTOLL_ISSUES_PATH}/7/activity?page=1`,
    ])
  })
})
