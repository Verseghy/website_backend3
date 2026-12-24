// @vitest-environment node
import fc from "fast-check"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"

import {
  createContentHandlers,
  isContentRefusal,
  parseContent,
  withStoredContent,
} from "./content-handlers"
import { onBodyChanges } from "./body-changes"
import { createDataProvider, type ResourceHandlers } from "./data-provider"
import { isRecord } from "./list-handlers"
import { forgetSavedBodies, noteSavedBody, savedBodyAt } from "./saved-bodies"
import { withSaveBasis } from "./stale-save"

/** The version that a record's form was filled with. */
const READ_AT = "2026-12-20T10:00:00.000001Z"

/** The version that each stored save below answers. */
const SAVED_AT = "2026-12-20T10:00:05.000001Z"

/** An invented record of a resource with a body, as its reader reads it. */
interface Row {
  readonly id: number
  readonly title: string
  readonly version: string
}

/**
 * The reader of {@link Row}: its three members, and nothing else.
 *
 * @param value - one record of an answer.
 * @returns the row, or `undefined` for another shape.
 */
function parseRow(value: unknown): Row | undefined {
  if (!isRecord(value)) {
    return undefined
  }
  const { id, title, version } = value
  return typeof id === "number" &&
    typeof title === "string" &&
    typeof version === "string"
    ? { id, title, version }
    : undefined
}

/** The record that each stored save below answers. */
const SAVED_ROW: Row = { id: 7, title: "Bemutatkozás", version: SAVED_AT }

beforeEach(() => {
  forgetSavedBodies()
})

describe("isContentRefusal", () => {
  it.each([
    "content_too_large",
    "content_too_deep",
    "content_not_normalisable",
    "invariant_violated",
  ])("names the reason %s", (value) => {
    expect(isContentRefusal(value)).toBe(true)
  })

  it.each([
    null,
    undefined,
    7,
    "",
    "content_unknown",
    // The server's codes are lower case; another case is no reason.
    "CONTENT_TOO_DEEP",
    "Content_too_large",
    ["content_too_deep"],
    { refusal: "content_too_deep" },
  ])("refuses %j", (value) => {
    expect(isContentRefusal(value)).toBe(false)
  })

  it("names no other text", () => {
    fc.assert(
      fc.property(fc.string(), (value) => {
        expect(isContentRefusal(value)).toBe(
          [
            "content_too_large",
            "content_too_deep",
            "content_not_normalisable",
            "invariant_violated",
          ].includes(value)
        )
      })
    )
  })
})

describe("parseContent", () => {
  it.each([
    { content: "<p>Szia</p>" },
    { content: "" },
    { content: null },
    ...(
      [
        "content_too_large",
        "content_too_deep",
        "content_not_normalisable",
        "invariant_violated",
      ] as const
    ).map((refusal) => ({ content: "", refusal })),
  ])("reads %j", (answer) => {
    expect(parseContent(answer)).toEqual(answer)
  })

  it.each([
    null,
    "<p>Szia</p>",
    {},
    { content: 7 },
    { content: "<p>Szia</p>", extra: true },
    // A refusal stands only beside the empty body that it explains.
    { content: "<p>Szia</p>", refusal: "content_too_deep" },
    { content: null, refusal: "content_too_deep" },
    { content: "", refusal: "content_unknown" },
    { content: "", refusal: null },
  ])("refuses %j", (value) => {
    expect(parseContent(value)).toBeUndefined()
  })

  it("reads any text as a body, and gives it back unchanged", () => {
    fc.assert(
      fc.property(fc.string(), (content) => {
        expect(parseContent({ content })).toEqual({ content })
      })
    )
  })
})

describe("withStoredContent", () => {
  const parseSaved = withStoredContent(parseRow)

  it("reads an answer without a canary as the record alone", () => {
    expect(parseSaved(SAVED_ROW)).toEqual(SAVED_ROW)
  })

  it("reads the canary's stored body beside the record", () => {
    const normalized = { content: "<p>x</p>", rules: [], removals: [] }
    expect(parseSaved({ ...SAVED_ROW, normalized })).toEqual({
      ...SAVED_ROW,
      storedContent: "<p>x</p>",
    })
  })

  it("reads what the canary counts, also beside a body it cannot read", () => {
    const rules = [{ rule: "comment_removed", count: 2 }]
    for (const content of ["<p>x</p>", 5]) {
      expect(
        parseSaved({
          ...SAVED_ROW,
          normalized: { content, rules, removals: [] },
        })
      ).toEqual({
        ...SAVED_ROW,
        storedContent: typeof content === "string" ? content : null,
        bodyChanges: rules,
      })
    }
  })

  it.each([
    ["null", null],
    ["a text", "<p>x</p>"],
    ["an object without content", { rules: [], removals: [] }],
    ["a content that is no text", { content: 5, rules: [], removals: [] }],
  ])(
    "marks a canary that is %s as a stored body it cannot read",
    (_, normalized) => {
      // The save was stored: the answer stays readable for its version.
      expect(parseSaved({ ...SAVED_ROW, normalized })).toEqual({
        ...SAVED_ROW,
        storedContent: null,
      })
    }
  )

  it("refuses an answer that the resource's reader refuses", () => {
    expect(parseSaved({ ...SAVED_ROW, version: 1 })).toBeUndefined()
    expect(parseSaved(null)).toBeUndefined()
  })
})

describe("createContentHandlers", () => {
  /**
   * The real provider with the body handlers of an invented resource
   * `pages` at `/pages`, over a resource `update` that answers `answer`, and
   * a `fetch` that answers `body` with `status`.
   *
   * @param options - the stubs' answers.
   * @param options.answer - what the resource's own update resolves with,
   *   or the error it rejects with.
   * @param options.body - the body of every fetched answer.
   * @param options.status - its status.
   * @returns the provider, the `fetch` stub and the update stub.
   */
  function provider(
    options: {
      readonly answer?: Readonly<Record<string, unknown>> | Error
      readonly body?: unknown
      readonly status?: number
    } = {}
  ) {
    const { answer = SAVED_ROW, body = null, status = 200 } = options
    const update = vi.fn<NonNullable<ResourceHandlers["update"]>>(() =>
      answer instanceof Error
        ? Promise.reject(answer)
        : Promise.resolve({ data: { ...answer } as never })
    )
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(new Response(JSON.stringify(body), { status }))
    )
    const handlers = createContentHandlers({
      resource: "pages",
      path: "/pages",
      update,
      sentBody: ({ content }) =>
        typeof content === "string" ? content : undefined,
    })
    return {
      fetch,
      update,
      data: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { pages: handlers },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  /** A form's values based on {@link READ_AT}. */
  const VALUES = withSaveBasis(
    { title: "Bemutatkozás" },
    { version: READ_AT, overwrite: false }
  )

  it("reads the record's body as the editor loads it, with the caller's signal", async () => {
    const { signal } = new AbortController()
    const answer = { content: "", refusal: "content_too_deep" }
    const { data, fetch } = provider({ body: answer })
    await expect(
      data.getContent("pages", { id: "7", signal })
    ).resolves.toEqual({ data: answer })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/pages/7/content",
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("refuses an answer that is no body", async () => {
    const { data } = provider({ body: { content: "<p>x</p>", refusal: "x" } })
    await expect(data.getContent("pages", { id: 7 })).rejects.toMatchObject({
      name: "UnreadableAnswerError",
      url: "/api/admin/pages/7/content",
    })
  })

  it("rejects with the server's refusal, such as a sanitiser without a place", async () => {
    const { data } = provider({
      body: {
        error: "server_busy",
        description: "English text",
        field: null,
        params: {},
      },
      status: 503,
    })
    await expect(data.getContent("pages", { id: 7 })).rejects.toMatchObject({
      status: 503,
    })
  })

  it("sends nothing for an id that names no record", async () => {
    const { data, fetch } = provider()
    await expect(data.getContent("pages", { id: "abc" })).rejects.toMatchObject(
      { status: 404 }
    )
    expect(fetch).not.toHaveBeenCalled()
  })

  describe("uploadEditorImage", () => {
    const IMAGE = {
      src: "/storage/uploads/pages/7/az%20udvar.png",
      width: 1400,
      height: 700,
    }
    const file = new File(["x"], "az udvar.png", { type: "image/png" })

    it("sends the image as the form's one part and answers its address and size", async () => {
      const { signal } = new AbortController()
      const { data, fetch } = provider({ body: IMAGE, status: 201 })
      await expect(
        data.uploadEditorImage("pages", { id: 7, file, signal })
      ).resolves.toEqual({ data: IMAGE })
      expect(fetch).toHaveBeenCalledExactlyOnceWith(
        "/api/admin/pages/7/editor-images",
        expect.objectContaining({ method: "POST", signal })
      )
      const form = fetch.mock.calls[0]?.[1]?.body as FormData
      expect([...form.keys()]).toEqual(["file"])
      expect(form.get("file")).toMatchObject({
        name: "az udvar.png",
        type: "image/png",
      })
    })

    it("rejects with the server's refusal", async () => {
      const { data } = provider({
        body: {
          error: "image_corrupt",
          description: "English text",
          field: "file",
          params: { format: "PNG" },
        },
        status: 422,
      })
      await expect(
        data.uploadEditorImage("pages", { id: 7, file })
      ).rejects.toMatchObject({ status: 422, message: "errors.image_corrupt" })
    })

    it.each([
      null,
      { ...IMAGE, src: null },
      { ...IMAGE, width: "1400" },
      { ...IMAGE, height: -1 },
    ])("refuses the answer %j", async (body) => {
      const { data } = provider({ body, status: 201 })
      await expect(
        data.uploadEditorImage("pages", { id: 7, file })
      ).rejects.toMatchObject({
        name: "UnreadableAnswerError",
        url: "/api/admin/pages/7/editor-images",
      })
    })
  })

  it("notes a sent body under the resource, which the server stored as it was", async () => {
    const { data, update } = provider()
    const values = { ...VALUES, content: "<p>Új</p>" }
    await expect(
      data.update("pages", { id: 7, data: values, previousData: SAVED_ROW })
    ).resolves.toEqual({ data: SAVED_ROW })
    expect(update).toHaveBeenCalledOnce()
    expect(savedBodyAt("pages", 7, SAVED_AT)).toEqual({
      kind: "written",
      content: "<p>Új</p>",
    })
    // A post of the same id and version has no note.
    expect(savedBodyAt("posts", 7, SAVED_AT)).toBeUndefined()
  })

  it("notes the canary's stored body, and answers the record without it", async () => {
    const { data } = provider({
      answer: { ...SAVED_ROW, storedContent: "<p>Új</p>" },
    })
    const { data: saved } = await data.update("pages", {
      id: 7,
      data: { ...VALUES, content: "<p>Új</p >" },
      previousData: SAVED_ROW,
    })
    expect(saved).toEqual(SAVED_ROW)
    expect(saved).not.toHaveProperty("storedContent")
    expect(savedBodyAt("pages", 7, SAVED_AT)).toEqual({
      kind: "written",
      content: "<p>Új</p>",
    })
  })

  it("reports what the server changed, once for the save, and answers the record without it", async () => {
    const told = vi.fn()
    const end = onBodyChanges(told)
    const changes = [{ rule: "comment_removed", count: 2 }]
    const { data } = provider({
      answer: {
        ...SAVED_ROW,
        storedContent: "<p>Új</p>",
        bodyChanges: changes,
      },
    })
    const { data: saved } = await data.update("pages", {
      id: 7,
      data: { ...VALUES, content: "<p>Új<!-- x --></p>" },
      previousData: SAVED_ROW,
    })
    end()
    expect(saved).toEqual(SAVED_ROW)
    expect(told).toHaveBeenCalledExactlyOnceWith({
      resource: "pages",
      record: SAVED_ROW,
      changes,
    })
  })

  it("reports a changed body of which no rule counted anything", async () => {
    const told = vi.fn()
    const end = onBodyChanges(told)
    const { data } = provider({
      answer: { ...SAVED_ROW, storedContent: "<p>Új</p>" },
    })
    await data.update("pages", {
      id: 7,
      data: { ...VALUES, content: "<p>Új</p >" },
      previousData: SAVED_ROW,
    })
    end()
    expect(told).toHaveBeenCalledExactlyOnceWith({
      resource: "pages",
      record: SAVED_ROW,
      changes: [],
    })
  })

  it("reports nothing for a save as it was sent, nor for a refused one", async () => {
    const told = vi.fn()
    const end = onBodyChanges(told)
    const params = {
      id: 7,
      data: { ...VALUES, content: "<p>Új</p>" },
      previousData: SAVED_ROW,
    }
    await provider().data.update("pages", params)
    await expect(
      provider({ answer: new Error("record_changed") }).data.update(
        "pages",
        params
      )
    ).rejects.toThrow("record_changed")
    end()
    expect(told).not.toHaveBeenCalled()
  })

  it("notes nothing for a canary whose body it cannot read", async () => {
    const { data } = provider({ answer: { ...SAVED_ROW, storedContent: null } })
    await data.update("pages", {
      id: 7,
      data: { ...VALUES, content: "<p>Új</p>" },
      previousData: SAVED_ROW,
    })
    expect(savedBodyAt("pages", 7, SAVED_AT)).toBeUndefined()
  })

  it("notes a kept body, which the form read for the save's basis", async () => {
    const { data } = provider()
    await data.update("pages", { id: 7, data: VALUES, previousData: SAVED_ROW })
    expect(savedBodyAt("pages", 7, SAVED_AT)).toEqual({
      kind: "kept",
      basis: READ_AT,
    })
  })

  it("notes nothing after a save over another one that sent no body", async () => {
    noteSavedBody("pages", 7, READ_AT, { kind: "written", content: "<p>R</p>" })
    const { data } = provider()
    const values = withSaveBasis(
      { title: "Bemutatkozás" },
      { version: READ_AT, overwrite: true }
    )
    await data.update("pages", { id: 7, data: values, previousData: SAVED_ROW })
    expect(savedBodyAt("pages", 7, SAVED_AT)).toBeUndefined()
    expect(savedBodyAt("pages", 7, READ_AT)).toBeUndefined()
  })

  it("leaves the note of the page's last stored save as it was after a refused save", async () => {
    const earlier = { kind: "written", content: "<p>Régi</p>" } as const
    noteSavedBody("pages", 7, READ_AT, earlier)
    const refusal = new Error("record_changed")
    const { data } = provider({ answer: refusal })
    await expect(
      data.update("pages", {
        id: 7,
        data: { ...VALUES, content: "<p>Új</p>" },
        previousData: SAVED_ROW,
      })
    ).rejects.toBe(refusal)
    expect(savedBodyAt("pages", 7, READ_AT)).toBe(earlier)
  })
})
