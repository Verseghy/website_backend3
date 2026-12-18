// @vitest-environment node
/**
 * The site settings' handlers (parity NEW-03): what they read of an answer,
 * what a save sends, and the routes they call, which have no id but the
 * history's. The rules are the server's
 * (`tests/requests/admin_site_settings.rs`). Every value is invented.
 */
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import type { SiteSettingsResponse } from "@/bindings/SiteSettingsResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { LOADED_REVISION } from "@/data-provider/loaded-revision"

import {
  SITE_SETTINGS_ID,
  SITE_SETTINGS_PATH,
  SITE_SETTINGS_RESOURCE,
  createSiteSettingsHandlers,
  parseSitePhone,
  parseSiteSettings,
  siteSettingsRequest,
} from "./site-settings-handlers"

/** The version of a record that was never saved, as backend3 sends it. */
const NEVER_SAVED = "1970-01-01T00:00:00Z"

/** A version of a saved record (ADR 0064). */
const V = "2026-12-11T08:00:00.000001Z"

/** The record before its first save. */
const EMPTY: SiteSettingsResponse = {
  id: 1,
  address: null,
  phones: [],
  contact_email: null,
  footer_email: null,
  om_identifier: null,
  version: NEVER_SAVED,
}

/** A filled record: two phones, one labelled, and the leading zero. */
const FILLED: SiteSettingsResponse = {
  id: 1,
  address: "6000 Kecskemét, Próba utca 1.",
  phones: [
    { number: "56/514-953", label: "Titkárság" },
    { number: "20/540-4896", label: null },
  ],
  contact_email: "iroda@example.test",
  footer_email: "web@example.test",
  om_identifier: "035992",
  version: V,
}

/**
 * The data provider with the site settings' handlers over a `fetch` stub.
 *
 * @param answer - the body of every answer, with status 200.
 * @returns the provider and the stub.
 */
function setUp(answer: unknown) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () =>
    Response.json(answer)
  )
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { [SITE_SETTINGS_RESOURCE]: createSiteSettingsHandlers() },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

describe("parseSitePhone", () => {
  it("reads a phone with exactly the binding's two members", () => {
    expect(
      parseSitePhone({ number: "1", label: "Porta", position: 0 })
    ).toEqual({ number: "1", label: "Porta" })
    expect(parseSitePhone({ number: "", label: null })).toEqual({
      number: "",
      label: null,
    })
  })

  it.each([
    ["no object", "56/514-953"],
    ["null", null],
    ["an array", ["1", null]],
    ["no number", { label: "Porta" }],
    ["a number that is not text", { number: 56514953, label: null }],
    ["no label", { number: "1" }],
    ["a label that is not text", { number: "1", label: 7 }],
  ])("refuses %s", (_what, value) => {
    expect(parseSitePhone(value)).toBeUndefined()
  })
})

describe("parseSiteSettings", () => {
  it("reads the empty and the filled record with exactly the binding's fields", () => {
    expect(parseSiteSettings(EMPTY)).toEqual(EMPTY)
    expect(
      parseSiteSettings({ ...FILLED, created_at: "2026-12-11T08:00:00Z" })
    ).toEqual(FILLED)
  })

  it.each([
    ["no object", "beállítások"],
    ["null", null],
    ["another id", { ...FILLED, id: 2 }],
    ["the id as text", { ...FILLED, id: "1" }],
    ["an address that is not text", { ...FILLED, address: 1 }],
    ["no phones", { ...FILLED, phones: undefined }],
    ["phones that are no list", { ...FILLED, phones: {} }],
    ["a phone of another shape", { ...FILLED, phones: [{ number: 1 }] }],
    ["a contact e-mail that is not text", { ...FILLED, contact_email: [] }],
    ["no footer e-mail", { ...FILLED, footer_email: undefined }],
    ["an OM identifier as a number", { ...FILLED, om_identifier: 35992 }],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { ...FILLED, version: undefined }],
    ["an empty version", { ...FILLED, version: "" }],
  ])("refuses %s", (_what, value) => {
    expect(parseSiteSettings(value)).toBeUndefined()
  })
})

describe("siteSettingsRequest", () => {
  it("takes the five writable fields as typed, and nothing else", () => {
    expect(
      siteSettingsRequest({
        ...FILLED,
        address: " Próba utca 1. ",
        phones: [
          { number: " 1 ", label: " Porta ", id: "x" },
          { number: "2", label: null },
        ],
        extra: true,
      })
    ).toEqual({
      address: " Próba utca 1. ",
      phones: [
        { number: " 1 ", label: " Porta " },
        { number: "2", label: null },
      ],
      contact_email: FILLED.contact_email,
      footer_email: FILLED.footer_email,
      om_identifier: "035992",
    })
  })

  it("sends emptied texts as null, an emptied number as empty text in its place, and no list as an empty one", () => {
    expect(
      siteSettingsRequest({
        address: null,
        phones: [{ number: "1" }, {}, { number: null, label: "" }, null],
        contact_email: "",
        om_identifier: 35992,
      })
    ).toEqual({
      address: null,
      phones: [
        { number: "1", label: null },
        { number: "", label: null },
        { number: "", label: "" },
        { number: "", label: null },
      ],
      contact_email: "",
      footer_email: null,
      om_identifier: null,
    })
    expect(siteSettingsRequest({ phones: "1" }).phones).toEqual([])
    expect(siteSettingsRequest({}).phones).toEqual([])
  })
})

describe("the site settings' handlers", () => {
  it("read and save the record on /api/admin/site-settings, without an id", async () => {
    const { fetch, provider } = setUp(FILLED)
    expect([SITE_SETTINGS_RESOURCE, SITE_SETTINGS_ID]).toEqual([
      "site_settings",
      1,
    ])
    // ra-core passes the id of the URL as text.
    await expect(
      provider.getOne(SITE_SETTINGS_RESOURCE, { id: "1" })
    ).resolves.toEqual({ data: FILLED })
    expect(String(fetch.mock.calls[0]?.[0])).toBe(
      `/api/admin${SITE_SETTINGS_PATH}`
    )
    expect(fetch.mock.calls[0]?.[1]?.method).toBe("GET")

    // The first save is based on the never-saved version, and a loaded
    // revision is sent as `revert_of`.
    await expect(
      provider.update(SITE_SETTINGS_RESOURCE, {
        id: 1,
        data: { ...EMPTY, address: "Próba utca 1.", [LOADED_REVISION]: 2 },
        previousData: EMPTY,
      })
    ).resolves.toEqual({ data: FILLED })
    const [updated, init] = fetch.mock.calls[1] ?? []
    expect([String(updated), init?.method]).toEqual([
      `/api/admin${SITE_SETTINGS_PATH}`,
      "PUT",
    ])
    expect(JSON.parse(String(init?.body))).toEqual({
      address: "Próba utca 1.",
      phones: [],
      contact_email: null,
      footer_email: null,
      om_identifier: null,
      version: NEVER_SAVED,
      revert_of: 2,
    })
  })

  it("answer 404 without a request for any id but the record's", async () => {
    const { fetch, provider } = setUp(FILLED)
    for (const id of [2, "2", 0, "x", "-1"]) {
      await expect(
        provider.getOne(SITE_SETTINGS_RESOURCE, { id })
      ).rejects.toMatchObject({ message: "errors.not_found", status: 404 })
      await expect(
        provider.update(SITE_SETTINGS_RESOURCE, {
          id,
          data: FILLED,
          previousData: FILLED,
        })
      ).rejects.toMatchObject({ message: "errors.not_found", status: 404 })
    }
    expect(fetch).not.toHaveBeenCalled()
  })

  it("refuse an answer that is not the record", async () => {
    for (const answer of [{ ...FILLED, id: 2 }, { data: [FILLED] }, null]) {
      const { provider } = setUp(answer)
      await expect(
        provider.getOne(SITE_SETTINGS_RESOURCE, { id: 1 })
      ).rejects.toMatchObject({ status: 200 })
    }
  })

  it("show a refusal of one phone's number at its input", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      Response.json(
        {
          error: "site_settings.phone_invalid",
          description: "d",
          field: "phones.1.number",
          params: {},
        },
        { status: 422 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [SITE_SETTINGS_RESOURCE]: createSiteSettingsHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    const refused = provider.update(SITE_SETTINGS_RESOURCE, {
      id: 1,
      data: FILLED,
      previousData: FILLED,
    })
    await expect(refused).rejects.toMatchObject({
      status: 422,
      body: { errors: { "phones.1.number": expect.any(String) } },
    })
  })
})

describe("the site settings' history", () => {
  it("reads the revisions, one revision and the entries of record 1", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async (input) =>
      Response.json(
        String(input).includes("/revisions/")
          ? { revision_no: 1, fields: [] }
          : { data: [], total: 0 }
      )
    )
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { [SITE_SETTINGS_RESOURCE]: createSiteSettingsHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      provider.getRevisions(SITE_SETTINGS_RESOURCE, { id: 1, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    await expect(
      provider.getRevisionFields(SITE_SETTINGS_RESOURCE, {
        id: 1,
        revisionNo: 1,
      })
    ).resolves.toEqual({ data: { revision_no: 1, fields: [] } })
    await expect(
      provider.getActivity(SITE_SETTINGS_RESOURCE, { id: 1, page: 1 })
    ).resolves.toEqual({ data: [], total: 0 })
    expect(fetch.mock.calls.map(([input]) => String(input))).toEqual([
      `/api/admin${SITE_SETTINGS_PATH}/1/revisions?page=1`,
      `/api/admin${SITE_SETTINGS_PATH}/1/revisions/1`,
      `/api/admin${SITE_SETTINGS_PATH}/1/activity?page=1`,
    ])
  })
})
