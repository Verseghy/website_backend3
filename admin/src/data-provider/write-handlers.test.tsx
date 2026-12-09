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
import { noteStoredFile, storedFile } from "./stored-files"
import {
  SavedWithoutImageError,
  createWriteHandlers,
  saveRefusalError,
} from "./write-handlers"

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

/** A record whose image has an address. */
interface Pictured {
  readonly id: number
  readonly title: string
  readonly image: string | null
}

/** The record before an update, and as an upload answers it. */
const OLD: Pictured = { id: 7, title: "Régi", image: "/storage/a.png" }
const UPLOADED: Pictured = { ...OLD, image: "/storage/b.png" }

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
      expect.objectContaining({ body: '{"title":"Régi","image":null}' })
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
    expect([...form.keys()]).toEqual(["file"])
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
      const last = { ...UPLOADED, title: "Új" }
      const { fetch, saved } = update(
        { image: FILE, ...change },
        json(200, UPLOADED),
        json(200, last)
      )
      await expect(saved).resolves.toEqual({ data: last })
      const [url, init] = fetch.mock.calls[1] ?? []
      expect([init?.method, url]).toEqual(["PUT", "/api/admin/pictured/7"])
      expect(JSON.parse(String(init?.body))).toEqual({
        ...sent,
        image: UPLOADED.image,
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
    expect(fetch.mock.calls[2]?.[1]?.body).toBe(
      JSON.stringify({ title: "Új", image: UPLOADED.image })
    )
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
   * The provider of the albums, over a server that keeps one.
   *
   * @param refuse - answers the upload of a file, by its name, in the server's
   *   place.
   * @param createsWithImage - the option of the same name.
   * @returns `create` and `update`, which take the form's values, and `sent`,
   *   each request: its path, and the uploaded file's name or the JSON body.
   */
  function setUpAlbums(
    refuse: (name: string) => Response | undefined = () => undefined,
    createsWithImage = true
  ) {
    let album = ALBUM
    const sent: [string, unknown][] = []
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
        if (!(init?.body instanceof FormData)) {
          const body = JSON.parse(String(init?.body)) as Partial<Album>
          sent.push([path, body])
          album = { ...album, ...body }
          return json(200, album)()
        }
        const { name } = init.body.get("file") as File
        sent.push([path, name])
        const refusal = refuse(name)
        if (refusal !== undefined) {
          return refusal
        }
        album = path.endsWith("/images")
          ? { ...album, images: [...album.images, `/new/${name}`] }
          : { ...album, image: `/new/${name}` }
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
      rejection,
      create: (data: Readonly<Record<string, unknown>>) => {
        album = { ...ALBUM, images: [] }
        return provider.create("albums", { data: { title: "Régi", ...data } })
      },
      update: (data: Readonly<Record<string, unknown>>) =>
        provider.update("albums", {
          id: ALBUM.id,
          data: { ...ALBUM, ...data },
          previousData: ALBUM,
        }),
    }
  }

  it("uploads the new files one by one, in their order, and nothing else when nothing else changed", async () => {
    const { sent, update } = setUpAlbums()
    const images = ["/a.png", file("c.png"), file("b.png")]
    await expect(update({ image: file("i.png"), images })).resolves.toEqual({
      data: {
        ...ALBUM,
        image: "/new/i.png",
        images: ["/a.png", "/new/c.png", "/new/b.png"],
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
