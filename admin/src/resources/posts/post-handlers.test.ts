// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import { createDataProvider } from "@/data-provider/data-provider"
import { withSaveBasis } from "@/data-provider/stale-save"

import {
  createPostHandlers,
  parseContent,
  parsePost,
  parsePostDefaults,
  parsePostLink,
  parseSavedPost,
  postEditRequest,
  postRequest,
} from "./post-handlers"
import { noteSavedBody, savedBodyAt } from "./saved-bodies"

/** An invented post with every field. */
const POST = {
  id: 7,
  title: "Őszi próbahír",
  description: "Rövid leírás",
  color: "#1E88E5",
  index_image: "/storage/posts_images/index/0f1e.png",
  images: ["/storage/posts_images/b.JPG", "/storage/posts_images/a.pdf"],
  label_ids: [2, 5],
  author_id: 3,
  author_name: "Próba szakkör",
  featured: true,
  date: "2026-10-24",
  published: true,
  version: "2026-11-30T08:00:00.000001Z",
}

/** An invented draft with nothing that a draft may lack. */
const DRAFT = {
  ...POST,
  description: null,
  index_image: null,
  images: [],
  label_ids: [],
  author_id: null,
  author_name: null,
  featured: false,
  date: null,
  published: false,
}

describe("parsePost", () => {
  it("reads a post and a bare draft with exactly the binding's fields", () => {
    expect(parsePost({ ...POST, preview_token: "x" })).toEqual(POST)
    expect(parsePost(DRAFT)).toEqual(DRAFT)
  })

  it("reads the deletion that the list of the trash sends with each post", () => {
    const trashed = {
      ...DRAFT,
      deleted: {
        at: "2026-12-01T08:00:00Z",
        by: { kind: "user", name: "Próba Szerkesztő", active: true },
      },
    }
    expect(parsePost(trashed)).toEqual(trashed)
  })

  it.each([
    ["no object", "bejegyzés"],
    ["null", null],
    ["an array", [POST]],
    ["an id as text", { ...POST, id: "7" }],
    ["no title", { ...POST, title: undefined }],
    // A save from it would be based on no version (ADR 0064).
    ["no version", { ...POST, version: undefined }],
    ["a version that is no text", { ...POST, version: 1 }],
    ["no description member", { ...POST, description: undefined }],
    ["a description that is not text", { ...POST, description: 5 }],
    ["no colour", { ...POST, color: null }],
    ["no image member", { ...POST, index_image: undefined }],
    [
      "an image on another host",
      { ...POST, index_image: "https://media.example/storage/posts_images/a" },
    ],
    [
      "an image of another folder",
      { ...POST, index_image: "/storage/uploads/a.png" },
    ],
    ["no gallery member", { ...POST, images: undefined }],
    ["an image of the gallery that is no text", { ...POST, images: [null] }],
    [
      "an image of the gallery of another folder",
      { ...POST, images: [...POST.images, "/storage/uploads/a.png"] },
    ],
    ["no labels member", { ...POST, label_ids: undefined }],
    ["a label's id as text", { ...POST, label_ids: [2, "5"] }],
    ["no author id member", { ...POST, author_id: undefined }],
    ["an author id as text", { ...POST, author_id: "3" }],
    ["an author that is not text", { ...POST, author_name: 1 }],
    ["a featured that is no boolean", { ...POST, featured: 1 }],
    ["a date that is not text", { ...POST, date: 20261024 }],
    ["no state", { ...POST, published: undefined }],
    ["a deletion of another shape", { ...POST, deleted: true }],
    [
      "a deletion without its instant",
      { ...POST, deleted: { by: { kind: "system" } } },
    ],
  ])("refuses %s", (_what, value) => {
    expect(parsePost(value)).toBeUndefined()
  })
})

describe("parsePostDefaults", () => {
  it("reads the day", () => {
    expect(parsePostDefaults({ date: "2026-07-15", more: 1 })).toEqual({
      date: "2026-07-15",
    })
  })

  it.each([
    null,
    "2026-07-15",
    {},
    { date: null },
    { date: 20260715 },
    { date: "2026. 07. 15." },
    { date: "2026-02-30" },
    { date: "2026-07-14T22:30:00Z" },
  ])("refuses %j", (value) => {
    expect(parsePostDefaults(value)).toBeUndefined()
  })
})

describe("postEditRequest", () => {
  it.each([
    [POST.index_image, POST.index_image],
    // The server refuses the save at the field (POS-H13).
    [null, null],
    [undefined, null],
    [new File(["x"], "kep.png"), null],
  ])("sends the properties, and the image %s as %s", (index_image, sent) => {
    expect(postEditRequest({ ...POST, index_image })).toEqual({
      ...postRequest(POST),
      index_image: sent,
      images: POST.images,
    })
  })

  it("sends no gallery for a form without one: the server refuses that, and keeps it", () => {
    const request = postEditRequest({ ...POST, images: undefined })
    expect(JSON.parse(JSON.stringify(request))).not.toHaveProperty("images")
  })

  it.each(["<h2>Új</h2>", ""])(
    "sends the body %j that the body editor holds",
    (content) => {
      expect(postEditRequest({ ...POST, content })).toEqual({
        ...postRequest(POST),
        index_image: POST.index_image,
        images: POST.images,
        content,
      })
    }
  )

  it.each([undefined, null, 7])(
    "sends no body for %j, so the server keeps the stored one byte for byte",
    (content) => {
      expect(postEditRequest({ ...POST, content })).not.toHaveProperty(
        "content"
      )
    }
  )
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
})

describe("postRequest", () => {
  it("sends the eight properties as typed, and nothing else of the record", () => {
    expect(postRequest({ ...POST, title: " Hír " })).toEqual({
      title: " Hír ",
      description: "Rövid leírás",
      date: "2026-10-24",
      label_ids: [2, 5],
      author_id: 3,
      color: "#1E88E5",
      featured: true,
      published: true,
    })
  })

  it.each([{}, { title: null, description: null, date: null, color: null }])(
    "sends emptied inputs so that the server refuses them at their fields: %j",
    (data) => {
      const links = { label_ids: [], author_id: null }
      const flags = { featured: false, published: false }
      expect(postRequest({ ...data, ...links, ...flags })).toEqual({
        title: "",
        description: null,
        date: null,
        color: "",
        ...links,
        ...flags,
      })
    }
  )

  it.each([
    [undefined, undefined],
    [[2, "5"], "3"],
  ])(
    "leaves labels %j and an author %j to the server instead of taking them off",
    (label_ids, author_id) => {
      expect(postRequest({ ...POST, label_ids, author_id })).toMatchObject({
        label_ids,
        author_id,
      })
    }
  )

  it("leaves a missing flag to the server instead of unpublishing the post", () => {
    const { featured, published } = postRequest({
      ...POST,
      featured: undefined,
      published: undefined,
    })
    expect([featured, published]).toEqual([undefined, undefined])
  })

  it("sends an emptied date input as no date", () => {
    expect(postRequest({ ...POST, date: "" }).date).toBeNull()
  })
})

describe("parsePostLink", () => {
  it.each([
    {
      kind: "preview",
      url: "https://www.example.test/posts/preview/7?token=Proba%2B1",
    },
    { kind: "preview", url: null },
    { kind: "public", url: "http://localhost:5150/posts/7" },
  ])("reads %j with exactly the binding's fields", (link) => {
    expect(parsePostLink({ ...link, token: "Proba" })).toEqual(link)
  })

  it.each([
    null,
    "https://www.example.test/posts/7",
    {},
    { kind: "public", url: null },
    { kind: "draft", url: "https://www.example.test/posts/7" },
    { kind: "preview" },
    { kind: "preview", url: 7 },
    { kind: "preview", url: "/posts/preview/7?token=a" },
    { kind: "public", url: "javascript:alert(1)" },
    { kind: "public", url: "ftp://www.example.test/posts/7" },
  ])("refuses %j", (value) => {
    expect(parsePostLink(value)).toBeUndefined()
  })

  it("needs no URL.canParse, which Safari 16 lacks", () => {
    const canParse = vi.spyOn(URL, "canParse").mockImplementation(() => {
      throw new TypeError("URL.canParse is not a function")
    })
    const link = { kind: "public", url: "https://www.example.test/posts/7" }
    expect(parsePostLink(link)).toEqual(link)
    expect(parsePostLink({ kind: "public", url: "/posts/7" })).toBeUndefined()
    expect(canParse).not.toHaveBeenCalled()
  })
})

describe("the link methods", () => {
  /**
   * The real provider with the posts' handlers over one canned answer.
   *
   * @param body - the answer's body.
   * @param status - its status.
   * @returns the provider and the `fetch` stub.
   */
  function provider(body: unknown, status = 200) {
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(new Response(JSON.stringify(body), { status }))
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { posts: createPostHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  const LINK = {
    kind: "preview",
    url: "https://www.example.test/posts/preview/7?token=Uj2",
  }

  it("reads the post's link with the caller's signal", async () => {
    const { signal } = new AbortController()
    const { provider: data, fetch } = provider(LINK)
    await expect(
      data.getPostLink("posts", { id: "7", signal })
    ).resolves.toEqual({ data: LINK })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/posts/7/link",
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("posts a new token without a body of its own", async () => {
    const { provider: data, fetch } = provider(LINK)
    await expect(
      data.regeneratePreviewToken("posts", { id: 7 })
    ).resolves.toEqual({ data: LINK })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/posts/7/preview-token",
      expect.objectContaining({ method: "POST", body: "{}" })
    )
  })

  it.each(["getPostLink", "regeneratePreviewToken"] as const)(
    "%s refuses an answer that is no link",
    async (method) => {
      const { provider: data } = provider({ kind: "public", url: null })
      await expect(data[method]("posts", { id: 7 })).rejects.toThrow()
    }
  )

  it.each(["getPostLink", "regeneratePreviewToken"] as const)(
    "%s sends nothing for an id that names no post",
    async (method) => {
      const { provider: data, fetch } = provider(LINK)
      await expect(data[method]("posts", { id: "abc" })).rejects.toMatchObject({
        status: 404,
      })
      expect(fetch).not.toHaveBeenCalled()
    }
  )
})

describe("the trash methods", () => {
  /**
   * The real provider with the posts' handlers, answering every request with
   * `body`.
   *
   * @param body - the answer's body.
   * @returns the provider and the `fetch` stub.
   */
  function provider(body: unknown) {
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(new Response(JSON.stringify(body), { status: 200 }))
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { posts: createPostHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  it("move a post to the trash and back, and read each answer as a post", async () => {
    const { provider: data, fetch } = provider(DRAFT)
    await expect(
      data.delete("posts", { id: 7, previousData: DRAFT })
    ).resolves.toEqual({ data: DRAFT })
    await expect(data.restore("posts", { id: 7 })).resolves.toEqual({
      data: DRAFT,
    })
    expect(fetch.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ["DELETE", "/api/admin/posts/7"],
      ["POST", "/api/admin/posts/7/restore"],
    ])
  })

  it("refuse an answer to a step that is no post", async () => {
    const { provider: data } = provider({ ...DRAFT, images: null })
    await expect(data.restore("posts", { id: 7 })).rejects.toThrow()
  })

  it.each([
    ["trashMany", "/api/admin/posts/delete"],
    ["restoreMany", "/api/admin/posts/restore"],
  ] as const)(
    "send %s with the ids, and return what became of each",
    async (method, path) => {
      const records = [7, 3].map((id) => ({ resource: "posts", id }))
      const locked = {
        error: "post.published_locked",
        field: null,
        params: {},
        description: "Publishing a post needs the permission",
      }
      const results = [
        { ...records[0], refusal: null },
        { ...records[1], refusal: locked },
      ]
      const { provider: data, fetch } = provider({ results })
      await expect(data[method]("posts", { records })).resolves.toEqual({
        data: results,
      })
      const [url, init] = fetch.mock.calls[0]
      expect([init?.method, url, init?.body]).toEqual([
        "POST",
        path,
        JSON.stringify({ ids: [7, 3] }),
      ])
    }
  )
})

describe("the body method", () => {
  /**
   * The real provider with the posts' handlers over one canned answer.
   *
   * @param body - the answer's body.
   * @param status - its status.
   * @returns the provider and the `fetch` stub.
   */
  function provider(body: unknown, status = 200) {
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(new Response(JSON.stringify(body), { status }))
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { posts: createPostHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  it("reads the post's body as the editor loads it, with the caller's signal", async () => {
    const { signal } = new AbortController()
    const answer = { content: "", refusal: "content_too_deep" }
    const { provider: data, fetch } = provider(answer)
    await expect(
      data.getContent("posts", { id: "7", signal })
    ).resolves.toEqual({ data: answer })
    expect(fetch).toHaveBeenCalledExactlyOnceWith(
      "/api/admin/posts/7/content",
      expect.objectContaining({ method: "GET", signal })
    )
  })

  it("refuses an answer that is no body", async () => {
    const { provider: data } = provider({ content: "<p>x</p>", refusal: "x" })
    await expect(data.getContent("posts", { id: 7 })).rejects.toThrow()
  })

  it("rejects with the server's refusal, such as a sanitiser without a place", async () => {
    const { provider: data } = provider(
      {
        error: "server_busy",
        description: "English text",
        field: null,
        params: {},
      },
      503
    )
    await expect(data.getContent("posts", { id: 7 })).rejects.toMatchObject({
      status: 503,
    })
  })

  it("sends nothing for an id that names no post", async () => {
    const { provider: data, fetch } = provider({ content: null })
    await expect(data.getContent("posts", { id: "abc" })).rejects.toMatchObject(
      { status: 404 }
    )
    expect(fetch).not.toHaveBeenCalled()
  })
})

describe("parseSavedPost", () => {
  it("reads a save's answer without a canary as the post alone", () => {
    expect(parseSavedPost(POST)).toEqual(POST)
  })

  it("reads the canary's stored body beside the post, and none of its counts", () => {
    const normalized = { content: "<p>x</p>", rules: [], removals: [] }
    expect(parseSavedPost({ ...POST, normalized })).toEqual({
      ...POST,
      storedContent: "<p>x</p>",
    })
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
      expect(parseSavedPost({ ...POST, normalized })).toEqual({
        ...POST,
        storedContent: null,
      })
    }
  )

  it("refuses an answer that is no post", () => {
    expect(parseSavedPost({ ...POST, version: 1 })).toBeUndefined()
    expect(parseSavedPost(null)).toBeUndefined()
  })
})

describe("the update and the saved body", () => {
  /** The version that each stored save below answers. */
  const SAVED = "2026-11-30T08:00:05.000001Z"

  /** A draft's values as its form sends them, based on {@link POST}'s version. */
  const VALUES = withSaveBasis(
    { ...POST, images: [] },
    { version: POST.version, overwrite: false }
  )

  /**
   * The real provider with the posts' handlers, answering each save with
   * `answer` at the version {@link SAVED}.
   *
   * @param answer - the members of the answer beside the post's.
   * @returns the provider and the `fetch` stub.
   */
  function provider(answer: Readonly<Record<string, unknown>> = {}) {
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(
        Response.json({ ...POST, images: [], version: SAVED, ...answer })
      )
    )
    return {
      fetch,
      provider: createDataProvider({
        apiBaseUrl: "/api/admin",
        resources: { posts: createPostHandlers() },
        fetch,
        sessionExpiry: createSessionExpiry(),
      }),
    }
  }

  /** The post that the update answers ra-core: no canary in any form. */
  const SAVED_POST = { ...POST, images: [], version: SAVED }

  it("notes a sent body, which the server stored as it was", async () => {
    const { provider: data, fetch } = provider()
    const values = { ...VALUES, content: "<p>Új</p>" }
    await expect(
      data.update("posts", { id: 7, data: values, previousData: POST })
    ).resolves.toEqual({ data: SAVED_POST })
    expect(fetch).toHaveBeenCalledOnce()
    expect(savedBodyAt(7, SAVED)).toEqual({
      kind: "written",
      content: "<p>Új</p>",
    })
  })

  it("notes the canary's stored body, and answers the post without it", async () => {
    const normalized = { content: "<p>Új</p>", rules: [], removals: [] }
    const { provider: data } = provider({ normalized })
    const values = { ...VALUES, content: "<p>Új</p >" }
    const { data: saved } = await data.update("posts", {
      id: 7,
      data: values,
      previousData: POST,
    })
    expect(saved).toEqual(SAVED_POST)
    expect(saved).not.toHaveProperty("storedContent")
    expect(savedBodyAt(7, SAVED)).toEqual({
      kind: "written",
      content: "<p>Új</p>",
    })
  })

  it("notes nothing for a canary whose body it cannot read", async () => {
    const { provider: data } = provider({ normalized: { content: null } })
    await data.update("posts", {
      id: 7,
      data: { ...VALUES, content: "<p>Új</p>" },
      previousData: POST,
    })
    expect(savedBodyAt(7, SAVED)).toBeUndefined()
  })

  it("notes a kept body, which the form read for the save's basis", async () => {
    const { provider: data } = provider()
    await data.update("posts", { id: 7, data: VALUES, previousData: POST })
    expect(savedBodyAt(7, SAVED)).toEqual({ kind: "kept", basis: POST.version })
  })

  it("forgets the post's note after a save over another one that sent no body", async () => {
    // An earlier save of this page, whose note the new version replaces.
    noteSavedBody(7, POST.version, { kind: "written", content: "<p>Régi</p>" })
    const { provider: data, fetch } = provider()
    const values = withSaveBasis(
      { ...POST, images: [] },
      { version: POST.version, overwrite: true }
    )
    await data.update("posts", { id: 7, data: values, previousData: POST })
    expect(JSON.parse(String(fetch.mock.calls[0]?.[1]?.body))).toMatchObject({
      overwrite: true,
    })
    expect(savedBodyAt(7, SAVED)).toBeUndefined()
    expect(savedBodyAt(7, POST.version)).toBeUndefined()
  })

  it("leaves the note of the page's last stored save as it was after a refused save", async () => {
    // The note of an earlier save, which the refusal stored nothing over.
    const earlier = { kind: "written", content: "<p>Régi</p>" } as const
    noteSavedBody(7, POST.version, earlier)
    const fetch = vi.fn<typeof globalThis.fetch>(() =>
      Promise.resolve(
        Response.json(
          {
            error: "record_changed",
            description: "English text",
            field: null,
            params: {},
          },
          { status: 409 }
        )
      )
    )
    const data = createDataProvider({
      apiBaseUrl: "/api/admin",
      resources: { posts: createPostHandlers() },
      fetch,
      sessionExpiry: createSessionExpiry(),
    })
    await expect(
      data.update("posts", {
        id: 7,
        data: { ...VALUES, content: "<p>Új</p>" },
        previousData: POST,
      })
    ).rejects.toMatchObject({ status: 409 })
    expect(fetch).toHaveBeenCalledOnce()
    expect(savedBodyAt(7, POST.version)).toBe(earlier)
  })
})
