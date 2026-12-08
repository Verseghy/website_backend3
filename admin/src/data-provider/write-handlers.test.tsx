/**
 * The generic write handlers (`./write-handlers.ts`), driven through
 * backend3's data provider against a `fetch` stub that answers as
 * `POST /api/admin/<resource>` and `PUT /api/admin/<resource>/{id}` do. How
 * a form shows the refusals is tested with the first forms
 * (`src/resources/labels/LabelForm.test.tsx`), and a save whose session
 * ended in `./expired-session-edit.test.tsx` and `e2e/session-expiry.spec.ts`.
 */
import { screen } from "@testing-library/react"
import { HttpError, ValidationError } from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { renderHungarian } from "@/test/render"

import { DataProviderConfigError, createDataProvider } from "./data-provider"
import { UnreadableAnswerError } from "./list-handlers"
import { LOADED_REVISION } from "./loaded-revision"
import { createWriteHandlers, saveRefusalError } from "./write-handlers"

/** The probe resource's options: a record with an id and a title. */
const PROBES = {
  path: "/probes",
  parseRow: (value: unknown) => {
    const { id, title } = (value ?? {}) as Record<string, unknown>
    return typeof id === "number" && typeof title === "string"
      ? { id, title }
      : undefined
  },
  toRequest: (data: Readonly<Record<string, unknown>>) => ({
    title: data.title,
  }),
}

/**
 * The data provider with the probe resource's write handlers.
 *
 * @param answer - makes the answer to every request.
 * @returns the provider and the `fetch` stub it calls.
 */
function setUp(answer: () => Response) {
  const fetch = vi.fn<typeof globalThis.fetch>(async () => answer())
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: { probes: createWriteHandlers(PROBES) },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

/**
 * A JSON answer.
 *
 * @param status - the HTTP status.
 * @param body - the body.
 * @returns what {@link setUp} takes.
 */
function json(status: number, body: unknown): () => Response {
  return () => new Response(JSON.stringify(body), { status })
}

/** A save of record 7, with the members ra-core adds to the DTO's. */
const UPDATE = {
  id: 7,
  data: { id: 7, title: "Új", extra: true },
  previousData: { id: 7, title: "Régi" },
}

describe("createWriteHandlers", () => {
  it("refuses a path that is not root-relative", () => {
    expect(() => createWriteHandlers({ ...PROBES, path: "probes" })).toThrow(
      DataProviderConfigError
    )
  })

  it("creates with POST, sending the request DTO only", async () => {
    const { fetch, provider } = setUp(json(201, { id: 7, title: "Új", x: 1 }))
    await expect(
      provider.create("probes", { data: UPDATE.data })
    ).resolves.toEqual({ data: { id: 7, title: "Új" } })
    expect(fetch.mock.calls).toEqual([
      [
        "/api/admin/probes",
        {
          method: "POST",
          credentials: "same-origin",
          headers: {
            Accept: "application/json",
            "Content-Type": "application/json",
          },
          body: '{"title":"Új"}',
        },
      ],
    ])
  })

  it("updates with PUT on the record's path", async () => {
    const { fetch, provider } = setUp(json(200, { id: 7, title: "Új" }))
    // ra-core passes the id of the URL as text.
    await expect(
      provider.update("probes", { ...UPDATE, id: "7" })
    ).resolves.toEqual({ data: { id: 7, title: "Új" } })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probes/7",
      expect.objectContaining({ method: "PUT", body: '{"title":"Új"}' })
    )
  })

  it("sends the number of a loaded revision beside the request DTO", async () => {
    const data = { ...UPDATE.data, [LOADED_REVISION]: 3 }
    const { fetch, provider } = setUp(json(200, { id: 7, title: "Új" }))
    await provider.update("probes", { ...UPDATE, data })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probes/7",
      expect.objectContaining({ body: '{"title":"Új","revert_of":3}' })
    )
  })

  it("shows a refused revision number as a notification: it has no input", async () => {
    const data = { ...UPDATE.data, [LOADED_REVISION]: 3 }
    const { provider } = setUp(
      json(422, {
        error: "invalid_revert_of",
        description: "the record has no revision 3 to revert to",
        field: "revert_of",
        params: {},
      })
    )
    const error: unknown = await provider
      .update("probes", { ...UPDATE, data })
      .catch((reason: unknown) => reason)
    expect(error).toMatchObject({
      status: 422,
      message: "errors.invalid_revert_of",
    })
    expect((error as HttpError).body).not.toHaveProperty("errors")
  })

  it("answers an id that cannot name a record with not_found, without a request", async () => {
    const { fetch, provider } = setUp(json(200, {}))
    await expect(
      provider.update("probes", { ...UPDATE, id: "7/../8" })
    ).rejects.toMatchObject({ status: 404, message: "errors.not_found" })
    expect(fetch).not.toHaveBeenCalled()
  })

  it.each([
    ["no JSON", () => new Response("<html>", { status: 200 })],
    ["no record", json(200, { id: 7 })],
    ["another record", json(200, { id: 8, title: "Új" })],
  ])("rejects an answer that is %s", async (_what, answer) => {
    const { provider } = setUp(answer)
    await expect(provider.update("probes", UPDATE)).rejects.toBeInstanceOf(
      UnreadableAnswerError
    )
  })

  it("rejects a network failure with the Hungarian notice and no status", async () => {
    const { provider } = setUp(() => {
      throw new TypeError("Failed to fetch")
    })
    const error: unknown = await provider
      .create("probes", { data: {} })
      .catch((reason: unknown) => reason)
    expect(error).toMatchObject({ message: "ra.notification.http_error" })
    expect(error).not.toBeInstanceOf(HttpError)
  })

  it("rejects a refused save with saveRefusalError", async () => {
    const { provider } = setUp(
      json(422, {
        error: "field_too_long",
        description: "d",
        field: "title",
        params: { max: 5 },
      })
    )
    await expect(provider.update("probes", UPDATE)).rejects.toMatchObject({
      status: 422,
      body: { field: "title", errors: { title: expect.any(String) } },
    })
  })
})

describe("saveRefusalError", () => {
  /** An envelope on the request's `title`. */
  const ENVELOPE = {
    error: "field_too_long",
    description: "English text",
    field: "title" as string | null,
    params: { max: 5 },
  }

  it.each([
    ["a known code", ENVELOPE, "Legfeljebb 5 karakter lehet."],
    [
      "a code this build does not know",
      { ...ENVELOPE, error: "newer" },
      "English text",
    ],
  ])(
    "gives the field of %s a message that ra-core's form renders",
    (_what, envelope, text) => {
      const error = saveRefusalError(422, envelope, { title: "" })
      expect(Object.keys(error.body.errors)).toEqual(["title"])
      // The format is ra-core's own and not exported: this fails if a
      // ra-core update changes it.
      renderHungarian(<ValidationError error={error.body.errors.title} />)
      expect(screen.getByText(text)).toBeInTheDocument()
    }
  )

  it.each([
    ["no field", { ...ENVELOPE, field: null }],
    ["a field the request lacks", { ...ENVELOPE, field: "other" }],
    ["an inherited member's name", { ...ENVELOPE, field: "toString" }],
  ])("leaves a refusal with %s to the notification", (_what, envelope) => {
    const error = saveRefusalError(422, envelope, { title: "" })
    expect(error).toMatchObject({
      status: 422,
      message: "errors.field_too_long",
    })
    expect(error.body.errors).toBeUndefined()
  })

  it("has the Hungarian notice for an answer without an envelope", () => {
    expect(saveRefusalError(502, undefined, { title: "" })).toMatchObject({
      status: 502,
      message: "ra.notification.http_error",
      body: null,
    })
  })
})
