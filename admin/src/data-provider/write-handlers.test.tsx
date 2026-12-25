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
import { beforeEach, describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { renderHungarian } from "@/test/render"

import { DataProviderConfigError, createDataProvider } from "./data-provider"
import { UnreadableAnswerError } from "./list-handlers"
import { LOADED_REVISION } from "./loaded-revision"
import { SAVE_BASIS, withSaveBasis, type SaveBasis } from "./stale-save"
import { noteStoredFile, storedFile } from "./stored-files"
import {
  SavedWithoutImageError,
  createWriteHandlers,
  readFormError,
  saveRefusalError,
  updateBasis,
} from "./write-handlers"

/** Versions of a record, each later than the one before (ADR 0064). */
const [V1, V2, V3] = [1, 2, 3].map(
  (n) => `2026-11-30T08:00:00.00000${String(n)}Z`
)

/** The probe resource's options: a record with an id, a title and a version. */
const PROBES = {
  path: "/probes",
  parseRow: (value: unknown) => {
    const { id, title, version } = (value ?? {}) as Record<string, unknown>
    return typeof id === "number" &&
      typeof title === "string" &&
      typeof version === "string"
      ? { id, title, version }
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

/**
 * A save of record 7, with the members ra-core adds to the DTO's: the form's
 * values hold the record's version.
 */
const UPDATE = {
  id: 7,
  data: { id: 7, title: "Új", version: V1, extra: true },
  previousData: { id: 7, title: "Régi", version: V1 },
}

/** Record 7 as the server answers its update. */
const SAVED = { id: 7, title: "Új", version: V2 }

/** The refusal of a save over a version that changed meanwhile. */
const RECORD_CHANGED_ENVELOPE = {
  error: "record_changed",
  description: "d",
  field: null,
  params: {},
}

describe("createWriteHandlers", () => {
  it("refuses a path that is not root-relative", () => {
    expect(() => createWriteHandlers({ ...PROBES, path: "probes" })).toThrow(
      DataProviderConfigError
    )
  })

  it("creates with POST, sending the request DTO only", async () => {
    const { fetch, provider } = setUp(json(201, { ...SAVED, x: 1 }))
    // A new record is based on no version.
    await expect(
      provider.create("probes", { data: UPDATE.data })
    ).resolves.toEqual({ data: SAVED })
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

  it("updates a resource of one record on the path that it names", async () => {
    const answer = json(200, SAVED)
    const fetch = vi.fn<typeof globalThis.fetch>(async () => answer())
    const provider = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: {
        probes: createWriteHandlers({ ...PROBES, recordPath: () => "/probe" }),
      },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(provider.update("probes", UPDATE)).resolves.toEqual({
      data: SAVED,
    })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probe",
      expect.objectContaining({
        method: "PUT",
        body: JSON.stringify({ title: "Új", version: V1 }),
      })
    )
  })

  it("updates with PUT on the record's path, with the version of its values", async () => {
    const { fetch, provider } = setUp(json(200, SAVED))
    // ra-core passes the id of the URL as text.
    await expect(
      provider.update("probes", { ...UPDATE, id: "7" })
    ).resolves.toEqual({ data: SAVED })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probes/7",
      expect.objectContaining({
        method: "PUT",
        body: JSON.stringify({ title: "Új", version: V1 }),
      })
    )
  })

  it("sends the number of a loaded revision beside the request DTO", async () => {
    const data = { ...UPDATE.data, [LOADED_REVISION]: 3 }
    const { fetch, provider } = setUp(json(200, SAVED))
    await provider.update("probes", { ...UPDATE, data })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/probes/7",
      expect.objectContaining({
        body: JSON.stringify({ title: "Új", version: V1, revert_of: 3 }),
      })
    )
  })

  it("sends the basis that the form passes in the data, overwrite included", async () => {
    const { fetch, provider } = setUp(json(200, SAVED))
    // The form's basis wins over the values' version, which a new reading
    // of the record may have moved on. Its key is never sent.
    const data = withSaveBasis(UPDATE.data, { version: V3, overwrite: true })
    await provider.update("probes", { ...UPDATE, data })
    expect(fetch.mock.calls[0]?.[1]?.body).toBe(
      JSON.stringify({ title: "Új", version: V3, overwrite: true })
    )
  })

  it("sends an unchanged record too: a save over a newer version is refused", async () => {
    const { fetch, provider } = setUp(
      json(409, {
        error: "record_changed",
        description: "d",
        field: null,
        params: {},
      })
    )
    const data = { ...UPDATE.previousData }
    const error: unknown = await provider
      .update("probes", { ...UPDATE, data })
      .catch((reason: unknown) => reason)
    expect(fetch).toHaveBeenCalledOnce()
    expect(error).toMatchObject({
      status: 409,
      message: "errors.record_changed",
      body: { error: "record_changed" },
    })
    // No input shows it: the form's notice does.
    expect((error as HttpError).body).not.toHaveProperty("errors")
  })

  it("bases the next save on the version that its own save answered", async () => {
    const { fetch, provider } = setUp(json(200, SAVED))
    await provider.update("probes", UPDATE)
    // A form whose record was not read again still holds V1.
    await provider.update("probes", UPDATE)
    expect(fetch.mock.calls.map(([, init]) => init?.body)).toEqual([
      JSON.stringify({ title: "Új", version: V1 }),
      JSON.stringify({ title: "Új", version: V2 }),
    ])
    // Another record knows nothing of it.
    await expect(
      provider.update("probes", {
        ...UPDATE,
        id: 8,
        data: { ...UPDATE.data, id: 8 },
      })
    ).rejects.toBeInstanceOf(UnreadableAnswerError)
    expect(fetch.mock.calls[2]?.[1]?.body).toBe(
      JSON.stringify({ title: "Új", version: V1 })
    )
  })

  it("refuses an update whose values name no version, without a request", async () => {
    const { fetch, provider } = setUp(json(200, SAVED))
    const data = { id: 7, title: "Új" }
    await expect(
      provider.update("probes", { ...UPDATE, data })
    ).rejects.toThrow(/ADR 0064/)
    expect(fetch).not.toHaveBeenCalled()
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

describe("updateBasis", () => {
  it("takes the form's basis first, then the values' version", () => {
    const basis = { version: V3, overwrite: true }
    expect(updateBasis(withSaveBasis({ version: V1 }, basis))).toEqual(basis)
    expect(updateBasis({ version: V1 })).toEqual({
      version: V1,
      overwrite: false,
    })
    // A basis of another shape is none.
    expect(updateBasis({ [SAVE_BASIS]: { version: "" }, version: V2 })).toEqual(
      { version: V2, overwrite: false }
    )
  })

  it.each([undefined, null, "", 7])(
    "refuses values whose version is %s, with what to do",
    (version) => {
      expect(() => updateBasis({ version })).toThrow(
        /pass a SaveBasis with its data, or read the record first/
      )
    }
  )
})

/** A record whose image has an address. */
interface Pictured {
  readonly id: number
  readonly version: string
  readonly title: string
  readonly image: string | null
}

/** The record before an update, and as an upload answers it. */
const OLD: Pictured = {
  id: 7,
  version: V1,
  title: "Régi",
  image: "/storage/a.png",
}
const UPLOADED: Pictured = { ...OLD, version: V2, image: "/storage/b.png" }

/**
 * The chosen file, a new one for each test: a stored file stays noted
 * (`./stored-files.ts`), so a later test would not upload the same `File`.
 */
let FILE: File
beforeEach(() => {
  FILE = new File(["x"], "kep.png", { type: "image/png" })
})

/**
 * The data provider with the write handlers of a resource with an image.
 *
 * @param answers - the answers, in the order of the requests.
 * @param createsWithImage - the option of the same name.
 * @returns the provider, and the `fetch` stub it calls.
 */
function setUpPictured(
  answers: readonly (() => Response)[],
  createsWithImage?: boolean
) {
  const left = [...answers]
  const fetch = vi.fn<typeof globalThis.fetch>(async () => {
    const answer = left.shift()
    if (answer === undefined) {
      throw new Error("one request too many")
    }
    return answer()
  })
  const provider = createDataProvider({
    apiBaseUrl: "/api/admin",
    resources: {
      pictured: createWriteHandlers<Pictured>({
        path: "/pictured",
        parseRow: (value) => value as Pictured,
        toRequest: ({ title }) => ({ title }),
        toUpdateRequest: ({ title, image }) => ({ title, image }),
        imageField: "image",
        createsWithImage,
      }),
    },
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  return { fetch, provider }
}

/**
 * The requests that a stub received.
 *
 * @param fetch - the stub.
 * @returns each request's method and URL.
 */
const sentTo = (fetch: ReturnType<typeof setUpPictured>["fetch"]) =>
  fetch.mock.calls.map(([url, init]) => [init?.method, url])

describe("a create with an image", () => {
  /** The new record, before its upload. */
  const CREATED: Pictured = { ...OLD, image: null }

  it.each([undefined, null, "/storage/a.png"])(
    "uploads nothing for the value %s, which is no file",
    async (image) => {
      const { fetch, provider } = setUpPictured([json(201, CREATED)])
      await expect(
        provider.create("pictured", { data: { title: "Régi", image } })
      ).resolves.toEqual({ data: CREATED })
      expect(fetch.mock.calls[0]?.[1]?.body).toBe('{"title":"Régi"}')
    }
  )

  it("saves the record, then uploads the file to it", async () => {
    const { fetch, provider } = setUpPictured([
      json(201, CREATED),
      json(200, UPLOADED),
    ])
    await expect(
      provider.create("pictured", { data: { title: "Régi", image: FILE } })
    ).resolves.toEqual({ data: UPLOADED })
    expect(sentTo(fetch)).toEqual([
      ["POST", "/api/admin/pictured"],
      ["POST", "/api/admin/pictured/7/image"],
    ])
    expect(fetch.mock.calls[0]?.[1]?.body).toBe('{"title":"Régi"}')
    const form = fetch.mock.calls[1]?.[1]?.body as FormData
    // Based on the version that the create answered.
    expect([...form.keys()]).toEqual(["fields", "file"])
    expect(form.get("fields")).toBe(
      JSON.stringify({ version: CREATED.version })
    )
    expect(form.get("file")).toMatchObject({ name: "kep.png" })
  })

  it("uploads nothing for a refused record, and the next save creates it", async () => {
    const { fetch, provider } = setUpPictured([
      json(422, {
        error: "field_required",
        description: "d",
        field: "title",
        params: {},
      }),
      json(201, CREATED),
      json(200, UPLOADED),
    ])
    await expect(
      provider.create("pictured", { data: { title: "", image: FILE } })
    ).rejects.toMatchObject({ body: { errors: { title: expect.any(String) } } })
    await provider.create("pictured", { data: { title: "Régi", image: FILE } })
    expect(sentTo(fetch)).toEqual([
      ["POST", "/api/admin/pictured"],
      ["POST", "/api/admin/pictured"],
      ["POST", "/api/admin/pictured/7/image"],
    ])
  })

  it.each([
    [
      "is refused",
      json(422, {
        error: "image_corrupt",
        description: "d",
        field: "file",
        params: { format: "PNG" },
      }),
      { status: 422, message: "errors.image_corrupt" },
    ],
    [
      "is forbidden by now",
      json(403, {
        error: "forbidden",
        description: "d",
        field: null,
        params: {},
      }),
      { status: 403, message: "errors.forbidden" },
    ],
    [
      "does not reach the server",
      () => {
        throw new TypeError("Failed to fetch")
      },
      { status: undefined, message: "ra.notification.http_error" },
    ],
    [
      "answers another record",
      json(200, { ...UPLOADED, id: 8 }),
      { status: undefined, message: "ra.notification.http_error" },
    ],
  ])(
    "names the saved record when the upload %s",
    async (_what, answer, expected) => {
      const { provider } = setUpPictured([json(201, CREATED), answer])
      const error: unknown = await provider
        .create("pictured", { data: { title: "Régi", image: FILE } })
        .catch((reason: unknown) => reason)
      expect(error).toBeInstanceOf(SavedWithoutImageError)
      expect(error).toMatchObject({ id: 7, ...expected })
      expect((error as SavedWithoutImageError).cause.message).toBe(
        expected.message
      )
      // ra-core would show the errors of a `body` in the create form.
      expect(error).not.toHaveProperty("body")
    }
  )
})

describe("a create that requires its image", () => {
  it("sends the request DTO, then the file, in one request", async () => {
    const { fetch, provider } = setUpPictured([json(201, UPLOADED)], true)
    await expect(
      provider.create("pictured", { data: { title: "Régi", image: FILE } })
    ).resolves.toEqual({ data: UPLOADED })
    expect(sentTo(fetch)).toEqual([["POST", "/api/admin/pictured"]])
    const init = fetch.mock.calls[0]?.[1]
    const parts = [...(init?.body as FormData)]
    expect(parts).toEqual([
      ["fields", '{"title":"Régi"}'],
      ["file", expect.objectContaining({ name: "kep.png" })],
    ])
    // The browser writes it, with the boundary.
    expect(new Headers(init?.headers).has("Content-Type")).toBe(false)
  })

  it.each([
    ["title", "field_required", "title"],
    ["image", "image_corrupt", "file"],
    // Without a file, which the form refuses before it sends anything.
    ["image", "post.index_image_required", "image"],
  ])(
    "shows a refusal at the input of %s: %s on %s",
    async (input, error, field) => {
      const refused = { error, description: "d", field, params: {} }
      const { fetch, provider } = setUpPictured([json(422, refused)], true)
      const image = field === "image" ? null : FILE
      const rejection: unknown = await provider
        .create("pictured", { data: { title: "", image } })
        .catch((reason: unknown) => reason)
      expect(rejection).toBeInstanceOf(HttpError)
      expect(rejection).toMatchObject({
        status: 422,
        body: { errors: { [input]: expect.any(String) } },
      })
      const form = fetch.mock.calls[0]?.[1]?.body as FormData
      expect(form.has("file")).toBe(image !== null)
    }
  )
})

describe("an update with an image", () => {
  /**
   * Saves `data` over {@link OLD}.
   *
   * @param data - the form's changed values.
   * @param answers - the answers, in the order of the requests.
   * @returns the update's promise, the `fetch` stub, and `save`, which sends
   *   another update through the same handlers.
   */
  function update(
    data: Readonly<Record<string, unknown>>,
    ...answers: readonly (() => Response)[]
  ) {
    const { fetch, provider } = setUpPictured(answers)
    const save = (next: Readonly<Record<string, unknown>>, id = OLD.id) =>
      provider.update("pictured", {
        id,
        data: { ...OLD, ...next },
        previousData: OLD,
      })
    return { fetch, saved: save(data), save }
  }

  it("sends an image's address in the update's own DTO, without an upload", async () => {
    const { fetch, saved } = update({ image: null }, json(200, OLD))
    await saved
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/pictured/7",
      expect.objectContaining({
        body: JSON.stringify({ title: "Régi", image: null, version: V1 }),
      })
    )
  })

  it("uploads a chosen file, and nothing else when nothing else changed", async () => {
    const { fetch, saved } = update({ image: FILE }, json(200, UPLOADED))
    await expect(saved).resolves.toEqual({ data: UPLOADED })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/pictured/7/image",
      {
        method: "POST",
        credentials: "same-origin",
        // No content type: the browser writes it, with the boundary.
        headers: { Accept: "application/json" },
        body: expect.any(FormData),
      }
    )
    const form = fetch.mock.calls[0]?.[1]?.body as FormData
    // The version first, so that the server compares it before the file.
    expect([...form.keys()]).toEqual(["fields", "file"])
    expect(form.get("fields")).toBe(JSON.stringify({ version: V1 }))
    expect(form.get("file")).toMatchObject({ name: "kep.png" })
  })

  it.each([
    ["another change", { title: "Új" }, { title: "Új" }],
    [
      "a loaded revision",
      { [LOADED_REVISION]: 3 },
      { title: "Régi", revert_of: 3 },
    ],
  ])(
    "saves %s after the upload, with the new address",
    async (_what, change, sent) => {
      const last = { ...UPLOADED, version: V3, title: "Új" }
      const { fetch, saved } = update(
        { image: FILE, ...change },
        json(200, UPLOADED),
        json(200, last)
      )
      await expect(saved).resolves.toEqual({ data: last })
      const [url, init] = fetch.mock.calls[1] ?? []
      expect([init?.method, url]).toEqual(["PUT", "/api/admin/pictured/7"])
      // Based on the upload's answer, which this save stored itself.
      expect(JSON.parse(String(init?.body))).toEqual({
        ...sent,
        image: UPLOADED.image,
        version: V2,
      })
    }
  )

  it("shows a refused file at the image's input, and saves nothing", async () => {
    const { fetch, saved } = update(
      { image: FILE, title: "Új" },
      json(422, {
        error: "image_corrupt",
        description: "d",
        field: "file",
        params: { format: "PNG" },
      })
    )
    const error: HttpError = await saved.then(
      () => Promise.reject(new Error("saved")),
      (reason: HttpError) => reason
    )
    expect(Object.keys(error.body.errors)).toEqual(["image"])
    renderHungarian(<ValidationError error={error.body.errors.image} />)
    expect(screen.getByText(/^A PNG kép sérült/)).toBeInTheDocument()
    expect(fetch).toHaveBeenCalledOnce()
  })

  it("does not upload a file again after a refused text, except for another record", async () => {
    const { fetch, saved, save } = update(
      { image: FILE, title: "" },
      json(200, UPLOADED),
      json(422, {
        error: "field_required",
        description: "d",
        field: "title",
        params: {},
      }),
      json(200, UPLOADED),
      json(200, { ...UPLOADED, id: 8 })
    )
    await expect(saved).rejects.toMatchObject({ status: 422 })
    // For the input, which says that the file is saved.
    expect(storedFile(FILE)).toEqual({
      path: "/pictured",
      id: 7,
      address: UPLOADED.image,
    })
    await save({ image: FILE, title: "Új" })
    await save({ image: FILE }, 8)
    expect(sentTo(fetch)).toEqual([
      ["POST", "/api/admin/pictured/7/image"],
      ["PUT", "/api/admin/pictured/7"],
      ["PUT", "/api/admin/pictured/7"],
      ["POST", "/api/admin/pictured/8/image"],
    ])
    // The form still holds V1: both texts are based on the upload's answer.
    expect(fetch.mock.calls[1]?.[1]?.body).toBe(
      JSON.stringify({ title: "", image: UPLOADED.image, version: V2 })
    )
    expect(fetch.mock.calls[2]?.[1]?.body).toBe(
      JSON.stringify({ title: "Új", image: UPLOADED.image, version: V2 })
    )
    const other = fetch.mock.calls[3]?.[1]?.body as FormData
    expect(other.get("fields")).toBe(JSON.stringify({ version: V1 }))
  })

  it("leaves a refusal that is not the file's to the notification", async () => {
    const { saved } = update(
      { image: FILE },
      json(507, {
        error: "insufficient_storage",
        description: "d",
        field: null,
        params: {},
      })
    )
    await expect(saved).rejects.toMatchObject({
      status: 507,
      message: "errors.insufficient_storage",
      body: expect.not.objectContaining({ errors: expect.anything() }),
    })
  })
})

describe("a save with a gallery", () => {
  /** The probe record: a title, an image of its own and a list of images. */
  interface Album extends Pictured {
    readonly images: readonly string[]
  }

  /** The record, as stored before each save. */
  const ALBUM: Album = { ...OLD, images: ["/a.png"] }

  /**
   * A chosen file.
   *
   * @param name - its name.
   * @returns the file.
   */
  const file = (name: string) => new File(["x"], name, { type: "image/png" })

  /** A refusal of a file's content. */
  const CORRUPT = {
    error: "image_corrupt",
    description: "d",
    field: "file",
    params: { format: "PNG" },
  }

  /**
   * The provider of the albums, over a server that keeps one, with its
   * version: each stored request gives it a new one, and a request based on
   * another is refused with `409 record_changed` unless it overwrites on
   * purpose (ADR 0064). The create, which no version is based on, is not
   * compared.
   *
   * @param refuse - answers the upload of a file, by its name, in the server's
   *   place.
   * @param createsWithImage - the option of the same name.
   * @returns `create` and `update`, which take the form's values (`update`
   *   also a form's basis), `sent`, each request: its path,
   *   and the uploaded file's name or the JSON body without its version,
   *   `based`, the version that each compared request sent, with a `!` when
   *   it overwrites, and `changeElsewhere`, which saves the album as another
   *   editor would.
   */
  function setUpAlbums(
    refuse: (name: string) => Response | undefined = () => undefined,
    createsWithImage = true
  ) {
    let album = ALBUM
    let versions = 1
    const sent: [string, unknown][] = []
    const based: string[] = []
    /**
     * Stores `changes` with the album's next version.
     *
     * @param changes - the changed fields.
     */
    const store = (changes: Partial<Album>) => {
      versions += 1
      const version = `2026-11-30T08:00:00.${String(versions).padStart(6, "0")}Z`
      album = { ...album, ...changes, version }
    }
    const provider = createDataProvider({
      apiBaseUrl: "/api",
      resources: {
        albums: createWriteHandlers<Album>({
          path: "/albums",
          parseRow: (value) => value as Album,
          toRequest: ({ title }) => ({ title }),
          toUpdateRequest: ({ title, image, images }) => ({
            title,
            image,
            images,
          }),
          imageField: "image",
          createsWithImage,
          galleryField: "images",
        }),
      },
      fetch: async (url, init) => {
        const path = String(url).replace("/api", "")
        const upload = init?.body instanceof FormData ? init.body : undefined
        const body = JSON.parse(
          String(upload === undefined ? init?.body : upload.get("fields"))
        ) as Record<string, unknown>
        const { version, overwrite, ...fields } = body
        if (path !== "/albums") {
          based.push(`${String(version)}${overwrite === true ? "!" : ""}`)
          if (version !== album.version && overwrite !== true) {
            sent.push([path, upload === undefined ? fields : "refused"])
            return json(409, RECORD_CHANGED_ENVELOPE)()
          }
        }
        if (upload === undefined) {
          sent.push([path, fields])
          store(fields as Partial<Album>)
          return json(200, album)()
        }
        const { name } = upload.get("file") as File
        sent.push([path, name])
        const refusal = refuse(name)
        if (refusal !== undefined) {
          return refusal
        }
        store(
          path.endsWith("/images")
            ? { images: [...album.images, `/new/${name}`] }
            : { image: `/new/${name}` }
        )
        return json(200, album)()
      },
      sessionExpiry: createSessionExpiry(),
    })
    const rejection = (save: Promise<unknown>) =>
      save.then(
        () => undefined,
        (reason: unknown) => reason
      )
    return {
      sent,
      based,
      rejection,
      changeElsewhere: () => store({ title: "Máshol" }),
      create: (data: Readonly<Record<string, unknown>>) => {
        album = { ...ALBUM, images: [] }
        return provider.create("albums", { data: { title: "Régi", ...data } })
      },
      update: (data: Readonly<Record<string, unknown>>, basis?: SaveBasis) =>
        provider.update("albums", {
          id: ALBUM.id,
          data:
            basis === undefined
              ? { ...ALBUM, ...data }
              : withSaveBasis({ ...ALBUM, ...data }, basis),
          previousData: ALBUM,
        }),
    }
  }

  it("bases each request of a save on what the one before it stored", async () => {
    const { based, update } = setUpAlbums()
    await update({ title: "Új", image: file("i.png"), images: [file("b.png")] })
    // The upload of the image, of the gallery's file, and the texts.
    expect(based).toEqual([V1, V2, V3])
  })

  it("stops a save at a newer version, and sends nothing after it", async () => {
    const { sent, based, rejection, update, changeElsewhere } = setUpAlbums()
    changeElsewhere()
    const images = [file("b.png"), file("c.png")]
    const error = await rejection(update({ title: "Új", images }))
    expect(error).toMatchObject({
      status: 409,
      message: "errors.record_changed",
    })
    expect(error).not.toHaveProperty("body.errors")
    expect(sent).toEqual([["/albums/7/images", "refused"]])
    expect(based).toEqual([V1])
    // Nothing was stored, so the next save is based on the same version.
    expect(storedFile(images[0])).toBeUndefined()
  })

  it("overwrites with the first request only, and bases the rest on its answer", async () => {
    const { based, update, changeElsewhere } = setUpAlbums()
    changeElsewhere()
    const { data } = await update(
      { title: "Új", images: [file("b.png")] },
      { version: V1, overwrite: true }
    )
    expect(data).toMatchObject({ title: "Új", images: ["/new/b.png"] })
    // The album was at V2: the upload on purpose stored V3, the texts V4.
    expect(based).toEqual([`${V1}!`, V3])
  })

  it("uploads the new files one by one, in their order, and nothing else when nothing else changed", async () => {
    const { sent, update } = setUpAlbums()
    const images = ["/a.png", file("c.png"), file("b.png")]
    await expect(update({ image: file("i.png"), images })).resolves.toEqual({
      data: {
        ...ALBUM,
        image: "/new/i.png",
        images: ["/a.png", "/new/c.png", "/new/b.png"],
        // Three uploads, each a save of its own.
        version: "2026-11-30T08:00:00.000004Z",
      },
    })
    expect(sent).toEqual([
      ["/albums/7/image", "i.png"],
      ["/albums/7/images", "c.png"],
      ["/albums/7/images", "b.png"],
    ])
  })

  it("saves the form's list after the uploads when it differs from the server's", async () => {
    const { sent, update } = setUpAlbums()
    // One image is taken out, and one brought back behind the new one.
    await update({ images: [file("b.png"), "/old.png"] })
    expect(sent).toEqual([
      ["/albums/7/images", "b.png"],
      [
        "/albums/7",
        {
          title: "Régi",
          image: ALBUM.image,
          images: ["/new/b.png", "/old.png"],
        },
      ],
    ])
  })

  it("shows every refused file at its place, and sends only what is missing the next time", async () => {
    const { sent, rejection, update } = setUpAlbums((name) =>
      name.startsWith("bad") ? json(422, CORRUPT)() : undefined
    )
    const [first, good, second] = [file("bad1"), file("good"), file("bad2")]
    const images = ["/a.png", first, good, second]
    const error = await rejection(update({ title: "Új", images }))
    expect(error).toBeInstanceOf(HttpError)
    const message = expect.stringContaining("errors.image_corrupt")
    expect(error).toMatchObject({ status: 422 })
    expect((error as HttpError).body.errors).toEqual({
      images: { 1: message, 3: message },
    })
    expect(sent.map(([, what]) => what)).toEqual(["bad1", "good", "bad2"])
    // The album has the good one already, which its input says.
    expect(storedFile(good)).toEqual({
      path: "/albums",
      id: 7,
      address: "/new/good",
    })
    expect([first, second].map(storedFile)).toEqual([undefined, undefined])

    sent.length = 0
    await update({ title: "Új", images: ["/a.png", good] })
    expect(sent).toEqual([
      [
        "/albums/7",
        { title: "Új", image: ALBUM.image, images: ["/a.png", "/new/good"] },
      ],
    ])
  })

  it("uploads a file that was stored for another resource's record of the same id", async () => {
    const { sent, update } = setUpAlbums()
    const other = file("b.png")
    noteStoredFile(other, { path: "/pictured", id: ALBUM.id, address: "/b" })
    await update({ images: [other] })
    expect(sent[0]).toEqual(["/albums/7/images", "b.png"])
    expect(storedFile(other)).toMatchObject({ path: "/albums", id: 7 })
  })

  it.each([
    [
      "the writer lock",
      json(403, {
        error: "post.published_locked",
        description: "d",
        field: null,
        params: {},
      }),
      { status: 403, message: "errors.post.published_locked" },
    ],
    [
      "a lost network",
      () => {
        throw new TypeError("Failed to fetch")
      },
      { message: "ra.notification.http_error" },
    ],
  ])("sends nothing more after %s", async (_what, answer, expected) => {
    const { sent, rejection, update } = setUpAlbums((name) =>
      name === "b.png" ? answer() : undefined
    )
    const images = ["a.png", "b.png", "c.png"].map(file)
    const error = await rejection(update({ images }))
    expect(error).toMatchObject(expected)
    expect(error).not.toHaveProperty("body.errors")
    expect(sent.map(([, what]) => what)).toEqual(["a.png", "b.png"])
  })

  it.each([
    [true, [["/albums", "i.png"]]],
    [
      false,
      [
        ["/albums", { title: "Régi" }],
        ["/albums/7/image", "i.png"],
      ],
    ],
  ])(
    "uploads a new record's list after the record (with its image: %s)",
    async (createsWithImage, first) => {
      const { sent, create } = setUpAlbums(undefined, createsWithImage)
      const images = [file("b.png"), file("a.png")]
      const { data } = await create({ image: file("i.png"), images })
      expect(data).toMatchObject({
        image: "/new/i.png",
        images: ["/new/b.png", "/new/a.png"],
      })
      expect(sent).toEqual([
        ...first,
        ["/albums/7/images", "b.png"],
        ["/albums/7/images", "a.png"],
      ])
    }
  )

  it.each([
    ["refused files", json(422, CORRUPT), 422, ["bad1", "bad2"]],
    [
      "a lost network",
      () => {
        throw new TypeError("Failed to fetch")
      },
      undefined,
      ["bad1", "good2", "bad2"],
    ],
  ])(
    "names the files that a new record misses after %s",
    async (_what, answer, status, missing) => {
      const { rejection, create } = setUpAlbums((name) =>
        name.startsWith("bad") ? answer() : undefined
      )
      const images = ["good1", "bad1", "good2", "bad2"].map(file)
      const error = await rejection(create({ image: file("i.png"), images }))
      expect(error).toBeInstanceOf(SavedWithoutImageError)
      expect(error).toMatchObject({ id: 7, status, missing })
      expect(error).not.toHaveProperty("body")
    }
  )
})

describe("readFormError", () => {
  /** An envelope on the request's `title`. */
  const ENVELOPE = {
    error: "field_too_long",
    description: "English text",
    field: "title",
    params: { max: 5 },
  }

  it("reads the message that saveRefusalError wrote, with its values", () => {
    const { body } = saveRefusalError(422, ENVELOPE, { title: "" })
    expect(readFormError(body.errors.title)).toEqual({
      message: "errors.field_too_long",
      args: { max: 5 },
    })
  })

  it("reads the text of a code that this build does not know", () => {
    const { body } = saveRefusalError(
      422,
      { ...ENVELOPE, error: "newer" },
      { title: "" }
    )
    expect(readFormError(body.errors.title)).toEqual({
      message: "English text",
      args: {},
    })
  })

  it("takes any other error as it is", () => {
    expect(readFormError("errors.image_not_allowed")).toEqual({
      message: "errors.image_not_allowed",
      args: {},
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

  it("gives a body over the sanitiser's limit its sizes at the body's input", () => {
    // A post's or a page's save whose body the content write service
    // refuses (ADR 0094): `hu.ts`'s message has no unit, so the byte counts
    // are filled in as sizes (ADR 0021 §5, `displayParams`).
    const error = saveRefusalError(
      422,
      {
        error: "content_too_large",
        description: "English text",
        field: "content",
        params: { limit: 2_097_152, actual: 3_145_728, measured: "input" },
      },
      { title: "", content: "<p>…</p>" }
    )
    expect(Object.keys(error.body.errors)).toEqual(["content"])
    renderHungarian(<ValidationError error={error.body.errors.content} />)
    expect(
      screen.getByText("A tartalom túl nagy (3 MB): legfeljebb 2 MB lehet.")
    ).toBeVisible()
  })

  it.each(["phones.1.number", "phones.0.label", "phones"])(
    "gives the field %s of an item of a list to its input",
    (field) => {
      const error = saveRefusalError(
        422,
        { ...ENVELOPE, field },
        {
          phones: [
            { number: "1", label: null },
            { number: "", label: null },
          ],
        }
      )
      expect(Object.keys(error.body.errors)).toEqual([field])
      renderHungarian(<ValidationError error={error.body.errors[field]} />)
      expect(screen.getByText("Legfeljebb 5 karakter lehet.")).toBeVisible()
    }
  )

  it.each([
    ["no field", { ...ENVELOPE, field: null }],
    ["a field the request lacks", { ...ENVELOPE, field: "other" }],
    ["an inherited member's name", { ...ENVELOPE, field: "toString" }],
    ["a member of a text", { ...ENVELOPE, field: "title.length" }],
    ["an empty step", { ...ENVELOPE, field: "title." }],
    ["an item the list lacks", { ...ENVELOPE, field: "phones.2.number" }],
    // The index is the last step here, so only the list's length refuses it:
    // react-hook-form would keep an error at an input that does not exist.
    ["an index at the list's end", { ...ENVELOPE, field: "phones.2" }],
    ["an index past the list's end", { ...ENVELOPE, field: "phones.5" }],
    ["an index with a leading zero", { ...ENVELOPE, field: "phones.01" }],
    ["a negative index", { ...ENVELOPE, field: "phones.-1" }],
    ["a list's own member", { ...ENVELOPE, field: "phones.length" }],
    ["a member an item lacks", { ...ENVELOPE, field: "phones.0.position" }],
  ])("leaves a refusal with %s to the notification", (_what, envelope) => {
    const error = saveRefusalError(422, envelope, {
      title: "",
      phones: [{ number: "1", label: null }, { number: "2" }],
    })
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
