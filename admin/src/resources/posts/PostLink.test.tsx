/**
 * The post's address on the „Közzététel” tab (parity POS-H06, POS-H07;
 * ADR 0018 §1.5; public-api.md O-6 as the maintainer answered it, D14) in the
 * whole admin over one `fetch` stub: a draft's preview link and its copy, a
 * draft without an author, whose copy waits for one, a published post's
 * address, the hint while the form's state or author differs from the stored
 * post, a new post, the question before a new preview link, the new link,
 * which forgets the copy of the old one, the refusal of a post published
 * meanwhile, a link that cannot be read, and that neither link stays in the
 * query or the mutation cache once the form is left, also when the new one
 * comes only then.
 * What the routes do is the server's (`tests/requests/admin_posts_links.rs`,
 * and `e2e/post-forms.spec.ts` against backend3).
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { PostLinkResponse } from "@/bindings/PostLinkResponse"
import type { PostResponse } from "@/bindings/PostResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"
import { held, settled } from "@/test/saved-form"

/** An invented draft with an author. */
const DRAFT: PostResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  title: "Őszi hír",
  description: null,
  color: "#1E88E5",
  index_image: "/storage/posts_images/index/2a3b.png",
  images: [],
  label_ids: [],
  author_id: 8,
  author_name: "Alma szakkör",
  featured: false,
  date: "2026-10-24",
  published: false,
}

/** An invented writer: `edit posts` without `publish posts`. */
const WRITER: MeResponse = {
  pid: "3c9a7e51-2b84-4d6f-8e10-5f2a1b3c4d5e",
  name: "Próba Író",
  email: "iro@example.test",
  scope: "admin",
  roles: ["writer"],
  permissions: ["edit posts"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    posts: ["list", "show", "create", "edit", "delete", "restore", "history"],
  },
}

/** An invented editor who may publish. */
const PUBLISHER: MeResponse = {
  ...WRITER,
  roles: [],
  permissions: ["edit posts", "publish posts"],
  access: {
    posts: [
      "list",
      "show",
      "create",
      "edit",
      "delete",
      "publish",
      "restore",
      "history",
    ],
  },
}

/** The draft's preview link, with a token that a query string encodes. */
const PREVIEW: PostLinkResponse = {
  kind: "preview",
  url: "https://www.example.test/posts/preview/7?token=Proba%2B1",
}

/** The link after a new token. */
const NEW_PREVIEW: PostLinkResponse = {
  kind: "preview",
  url: "https://www.example.test/posts/preview/7?token=Uj2",
}

/** The published post's address. */
const PUBLIC: PostLinkResponse = {
  kind: "public",
  url: "https://www.example.test/posts/7",
}

/** The live authors that the author picker offers. */
const AUTHORS = [
  { id: 3, name: "Őz szakkör" },
  { id: 8, name: "Alma szakkör" },
].map((author) => ({
  ...author,
  description: null,
  image: null,
  version: "2026-11-30T08:00:00.000003Z",
}))

const { link } = hu.resources.posts

/** What a test changes of the stub's answers. */
interface Stub {
  /** The post; {@link DRAFT} by default. */
  readonly post?: PostResponse
  /** The signed-in account; {@link WRITER} by default. */
  readonly me?: MeResponse
  /** The answer of the link route; {@link PREVIEW} by default. */
  readonly read?: () => Response | Promise<Response>
  /** The answer to a new token; {@link NEW_PREVIEW} by default. */
  readonly answer?: () => Response | Promise<Response>
}

/**
 * Mounts the admin at `entry`, signed in, over a stub.
 *
 * @param entry - the initial path.
 * @param stub - see {@link Stub}.
 * @returns the query client, and the writes, the paths read and the readings
 *   of the post's activity received so far.
 */
function mount(
  entry: string,
  {
    post = DRAFT,
    me = WRITER,
    read = () => Response.json(PREVIEW),
    answer = () => Response.json(NEW_PREVIEW),
  }: Stub = {}
) {
  const requests = { writes: [] as string[], reads: [] as string[] }
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname, searchParams } = new URL(
      String(input),
      "https://backend3.example"
    )
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      requests.writes.push(`${method} ${path}`)
      return answer()
    }
    requests.reads.push(path)
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/posts/defaults":
        return Response.json({ date: "2026-07-15" })
      case "/posts":
        return Response.json({ data: [post], total: 1 })
      case "/posts/7":
        return Response.json(post)
      case "/posts/7/link":
        return read()
      // The body that the „Tartalom” tab's editor loads (PostForm.test.tsx).
      case "/posts/7/content":
        return Response.json({ content: "<p>Szöveg</p>" })
      case "/authors": {
        // The picker's list, and its `getMany` of the chosen ids.
        const ids = searchParams.getAll("id")
        const data = AUTHORS.filter(
          ({ id }) => ids.length === 0 || ids.includes(String(id))
        )
        return Response.json({ data, total: data.length })
      }
      case "/labels":
      case "/posts/7/revisions":
      case "/posts/7/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  const sessionExpiry = createSessionExpiry()
  const queryClient = new QueryClient()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(providers)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return { queryClient, requests, router }
}

/**
 * Opens the „Közzététel” tab once the form is on screen.
 *
 * @returns the queries inside its panel.
 */
async function openPublishing() {
  const tab = await screen.findByRole("tab", {
    name: hu.resources.posts.tabs.publishing,
  })
  await userEvent.click(tab)
  return within(screen.getByRole("tabpanel"))
}

/**
 * Asks for a new preview link and says yes to the question.
 *
 * @param panel - the queries of {@link openPublishing}.
 */
async function askForNewLink(
  panel: Awaited<ReturnType<typeof openPublishing>>
): Promise<void> {
  await userEvent.click(
    await panel.findByRole("button", { name: link.regenerate })
  )
  const dialog = within(await screen.findByRole("dialog"))
  await userEvent.click(dialog.getByRole("button", { name: link.regenerate }))
}

/** How often the post's activity was read. */
const activityReads = (reads: readonly string[]) =>
  reads.filter((path) => path === "/posts/7/activity").length

/**
 * Chooses an author in the picker of the „Tulajdonságok” tab, and closes it.
 *
 * @param name - the author's name.
 */
async function pickAuthor(name: string): Promise<void> {
  await userEvent.click(
    screen.getByRole("tab", { name: hu.resources.posts.tabs.properties })
  )
  await userEvent.click(screen.getByRole("button", { name: /^Szerző / }))
  await userEvent.click(await screen.findByRole("option", { name }))
  await userEvent.keyboard("{Escape}")
  await waitFor(() => {
    expect(screen.queryByRole("option")).toBeNull()
  })
}

/**
 * What the query and the mutation caches hold, as one text.
 *
 * @param queryClient - the admin's query client.
 * @returns the data of every cached query and mutation, as JSON.
 */
function cachedData(queryClient: QueryClient): string {
  const queries = queryClient.getQueryCache().getAll()
  const mutations = queryClient.getMutationCache().getAll()
  return [...queries, ...mutations]
    .map(({ state }) => JSON.stringify(state.data))
    .join()
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters, and sonner's toasts.
  localStorage.clear()
  toast.dismiss()
})

describe("a draft's preview link", () => {
  it("is shown read only and copied", async () => {
    const user = userEvent.setup()
    mount("/admin/posts/7")
    const panel = await openPublishing()
    const field = await panel.findByRole("textbox", { name: link.preview })
    expect(field).toHaveValue(PREVIEW.url)
    expect(field).toHaveAttribute("readonly")
    expect(field).toHaveAccessibleDescription(link.preview_help)

    await user.click(panel.getByRole("button", { name: link.copy_preview }))
    expect(await panel.findByText(link.copied)).toBeVisible()
    expect(await navigator.clipboard.readText()).toBe(PREVIEW.url)
  })

  it("says so when it cannot be copied", async () => {
    const user = userEvent.setup()
    mount("/admin/posts/7")
    const panel = await openPublishing()
    await panel.findByRole("textbox", { name: link.preview })
    vi.spyOn(navigator.clipboard, "writeText").mockRejectedValue(new Error())
    await user.click(panel.getByRole("button", { name: link.copy_preview }))
    expect(await panel.findByText(link.copy_failed)).toBeVisible()
  })

  it("waits for an author: the copy is disabled under a hint", async () => {
    mount("/admin/posts/7", {
      post: { ...DRAFT, author_id: null, author_name: null },
      read: () => Response.json({ kind: "preview", url: null }),
    })
    const panel = await openPublishing()
    const copy = await panel.findByRole("button", { name: link.copy_preview })
    expect(copy).toBeDisabled()
    expect(copy).toHaveAccessibleDescription(link.needs_author)
    expect(panel.queryByRole("textbox")).toBeNull()
    // Its old link can still be ended.
    expect(panel.getByRole("button", { name: link.regenerate })).toBeEnabled()
  })

  it("says that the switches count after the save", async () => {
    mount("/admin/posts/7", { me: PUBLISHER })
    const panel = await openPublishing()
    await panel.findByRole("textbox", { name: link.preview })
    expect(panel.queryByText(link.saved_state)).toBeNull()
    await userEvent.click(
      panel.getByRole("switch", { name: hu.enums.post_state.published })
    )
    expect(panel.getByText(link.saved_state)).toBeVisible()
    // Still the stored draft's link.
    expect(panel.getByRole("textbox", { name: link.preview })).toHaveValue(
      PREVIEW.url
    )
  })

  it("says that an author counts after the save, and the copy waits for it", async () => {
    const { requests } = mount("/admin/posts/7", {
      post: { ...DRAFT, author_id: null, author_name: null },
      read: () => Response.json({ kind: "preview", url: null }),
    })
    let panel = await openPublishing()
    await panel.findByRole("button", { name: link.copy_preview })
    expect(panel.queryByText(link.saved_state)).toBeNull()

    await pickAuthor("Őz szakkör")
    panel = await openPublishing()
    // The form has an author now, the stored draft has none (D14).
    expect(panel.getByText(link.saved_state)).toBeVisible()
    expect(
      panel.getByRole("button", { name: link.copy_preview })
    ).toBeDisabled()
    expect(panel.queryByRole("textbox")).toBeNull()
    expect(requests.writes).toEqual([])
  })

  it("says so when it cannot be read", async () => {
    // ra-core logs a refused call in development.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    mount("/admin/posts/7", { read: refusal(404, "not_found") })
    const panel = await openPublishing()
    expect(await panel.findByText(link.load_failed)).toBeVisible()
  })
})

describe("a published post", () => {
  it("shows its address, and no new preview link", async () => {
    const user = userEvent.setup()
    mount("/admin/posts/7", {
      me: PUBLISHER,
      post: { ...DRAFT, published: true },
      read: () => Response.json(PUBLIC),
    })
    const panel = await openPublishing()
    const field = await panel.findByRole("textbox", { name: link.public })
    expect(field).toHaveValue(PUBLIC.url)
    expect(field).toHaveAccessibleDescription(link.public_help)
    expect(panel.queryByRole("button", { name: link.regenerate })).toBeNull()
    await user.click(panel.getByRole("button", { name: link.copy_public }))
    expect(await navigator.clipboard.readText()).toBe(PUBLIC.url)
  })
})

describe("a new post", () => {
  it("has no address until its first save, and asks for none", async () => {
    const { requests } = mount("/admin/posts/create")
    const panel = await openPublishing()
    expect(panel.getByText(link.after_save)).toBeVisible()
    expect(panel.queryByRole("textbox")).toBeNull()
    expect(requests.reads.filter((path) => path.endsWith("/link"))).toEqual([])
  })
})

describe("a new preview link", () => {
  it("asks first, and a cancelled question changes nothing", async () => {
    const { requests } = mount("/admin/posts/7")
    const panel = await openPublishing()
    await userEvent.click(
      await panel.findByRole("button", { name: link.regenerate })
    )
    const dialog = within(await screen.findByRole("dialog"))
    expect(dialog.getByText(link.regenerate_ask)).toBeVisible()
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.cancel })
    )
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(requests.writes).toEqual([])
  })

  it("replaces the link, which the history records", async () => {
    const user = userEvent.setup()
    const { requests } = mount("/admin/posts/7")
    const panel = await openPublishing()
    // The history panel below the form, whose activity shows the entry.
    await user.click(
      await screen.findByRole("button", { name: hu.history.title })
    )
    await waitFor(() => {
      expect(activityReads(requests.reads)).toBe(1)
    })
    // The old link was copied: the new one has not been.
    await user.click(
      await panel.findByRole("button", { name: link.copy_preview })
    )
    expect(await panel.findByText(link.copied)).toBeVisible()
    await user.click(panel.getByRole("button", { name: link.regenerate }))
    const before = activityReads(requests.reads)
    const dialog = within(await screen.findByRole("dialog"))
    await user.click(dialog.getByRole("button", { name: link.regenerate }))
    await waitFor(() => {
      expect(panel.getByRole("textbox", { name: link.preview })).toHaveValue(
        NEW_PREVIEW.url
      )
    })
    expect(panel.queryByText(link.copied)).toBeNull()
    expect(requests.writes).toEqual(["POST /posts/7/preview-token"])
    expect(await screen.findByText(link.regenerated)).toBeVisible()
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    await waitFor(() => {
      expect(activityReads(requests.reads)).toBeGreaterThan(before)
    })
    // The answer is the link; the post's link is not read again for it.
    expect(
      requests.reads.filter((path) => path === "/posts/7/link")
    ).toHaveLength(1)
  })

  it("is not asked for in a form whose save leads away", async () => {
    // It would end the old link, and nobody would see the new one.
    const { requests } = mount("/admin/posts/7", {
      answer: () => new Promise<never>(() => undefined),
    })
    const panel = await openPublishing()
    const regenerate = await panel.findByRole("button", {
      name: link.regenerate,
    })
    await userEvent.click(
      screen.getByRole("button", { name: hu.app.form.save_and_back })
    )
    await waitFor(() => {
      expect(requests.writes).toEqual(["PUT /posts/7"])
    })
    await userEvent.click(regenerate)
    act(() => {
      regenerate.focus()
    })
    await userEvent.keyboard("{Enter} ")
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(requests.writes).toEqual(["PUT /posts/7"])
  })

  it("is refused for a post published meanwhile, which is read again", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { requests } = mount("/admin/posts/7", {
      answer: refusal(409, "post.not_draft"),
    })
    const panel = await openPublishing()
    await userEvent.click(
      await panel.findByRole("button", { name: link.regenerate })
    )
    const readings = requests.reads.filter((path) => path === "/posts/7").length
    const dialog = within(await screen.findByRole("dialog"))
    await userEvent.click(dialog.getByRole("button", { name: link.regenerate }))
    expect(await screen.findByText(hu.errors["post.not_draft"])).toBeVisible()
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    await waitFor(() => {
      expect(
        requests.reads.filter((path) => path === "/posts/7").length
      ).toBeGreaterThan(readings)
    })
    expect(panel.getByRole("textbox", { name: link.preview })).toHaveValue(
      PREVIEW.url
    )
  })

  it("is not kept after the form is left, nor is a new one", async () => {
    const { queryClient, router } = mount("/admin/posts/7")
    const panel = await openPublishing()
    await askForNewLink(panel)
    await waitFor(() => {
      expect(panel.getByRole("textbox", { name: link.preview })).toHaveValue(
        NEW_PREVIEW.url
      )
    })
    // While the form shows it, the link's query holds it, and nothing else.
    expect(cachedData(queryClient)).toContain("token=Uj2")
    expect(
      JSON.stringify(
        queryClient
          .getMutationCache()
          .getAll()
          .map(({ state }) => state.data)
      )
    ).not.toContain("token=")
    await router.navigate("/admin/posts")
    await waitFor(() => {
      // The link's query has gone with the form.
      expect(cachedData(queryClient)).not.toContain("token=")
    })
  })

  it("is kept nowhere when it comes after the form was left", async () => {
    const answer = held<Response>()
    const { queryClient, requests, router } = mount("/admin/posts/7", {
      answer: () => answer.promise,
    })
    await askForNewLink(await openPublishing())
    await waitFor(() => {
      expect(requests.writes).toEqual(["POST /posts/7/preview-token"])
    })
    await router.navigate("/admin/posts")
    await waitFor(() => {
      expect(cachedData(queryClient)).not.toContain("token=")
    })

    answer.letGo(Response.json(NEW_PREVIEW))
    // Said on the list, too: the old link has ended.
    expect(await screen.findByText(link.regenerated)).toBeVisible()
    expect(cachedData(queryClient)).not.toContain("token=")
  })

  it("is shown when it comes after the form was left and opened again", async () => {
    const answer = held<Response>()
    const { requests, router } = mount("/admin/posts/7", {
      answer: () => answer.promise,
    })
    await askForNewLink(await openPublishing())
    await waitFor(() => {
      expect(requests.writes).toEqual(["POST /posts/7/preview-token"])
    })
    await router.navigate("/admin/posts")
    await waitFor(() => {
      expect(screen.queryByRole("tab")).toBeNull()
    })
    await router.navigate("/admin/posts/7")
    const panel = await openPublishing()
    // Read again before the answer: the link that the answer ends.
    const field = await panel.findByRole("textbox", { name: link.preview })
    expect(field).toHaveValue(PREVIEW.url)

    answer.letGo(Response.json(NEW_PREVIEW))
    await waitFor(() => {
      expect(field).toHaveValue(NEW_PREVIEW.url)
    })
  })

  it("is shown when it comes while the form that was opened again still reads the link, whose old one comes last", async () => {
    // ra-core logs the read that the new link cuts off, as no browser does
    // (`src/data-provider/abort-signal.test.tsx`).
    const logged = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    const answer = held<Response>()
    const reading = held<Response>()
    let isOpenedAgain = false
    const { queryClient, requests, router } = mount("/admin/posts/7", {
      answer: () => answer.promise,
      read: () => (isOpenedAgain ? reading.promise : Response.json(PREVIEW)),
    })
    const linkReads = () =>
      requests.reads.filter((path) => path === "/posts/7/link")
    await askForNewLink(await openPublishing())
    await waitFor(() => {
      expect(requests.writes).toEqual(["POST /posts/7/preview-token"])
    })
    await router.navigate("/admin/posts")
    await waitFor(() => {
      expect(screen.queryByRole("tab")).toBeNull()
    })
    isOpenedAgain = true
    await router.navigate("/admin/posts/7")
    const panel = await openPublishing()
    await waitFor(() => {
      expect(linkReads()).toHaveLength(2)
    })

    answer.letGo(Response.json(NEW_PREVIEW))
    expect(await screen.findByText(link.regenerated)).toBeVisible()
    // The server read it before it made the new one.
    reading.letGo(Response.json(PREVIEW))
    const field = await panel.findByRole("textbox", { name: link.preview })
    await settled()
    expect(field).toHaveValue(NEW_PREVIEW.url)
    expect(linkReads()).toHaveLength(2)

    expect(logged.mock.calls.flat().map(String)).toEqual([
      "AbortError: This operation was aborted",
    ])

    // And it goes with the form, as any other.
    await router.navigate("/admin/posts")
    await waitFor(() => {
      expect(cachedData(queryClient)).not.toContain("token=")
    })
  })
})
