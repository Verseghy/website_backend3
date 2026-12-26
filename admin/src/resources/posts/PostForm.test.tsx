/**
 * The post forms (parity POS-F01, POS-F02, POS-H04, POS-H11, POS-H13, POS-H14;
 * SHR-06, SHR-07, SHR-08, SHR-18, NEW-06) in the whole admin over one `fetch`
 * stub: the tabs, the server's today on a new post and on an undated draft, the
 * labels and the author, the required index image, what each save sends, the
 * refusals at their inputs, the history with a revert, the switches of the
 * „Közzététel” tab, which a revert leaves as they are (ADR 0063), also when
 * the version lacks the author that a published post needs, the edit page's
 * „Törlés”, a published post, which is read only and has no „Törlés”
 * without „publish posts” (ADR 0018 §1.2), and the body on the „Tartalom”
 * tab (POS-C02): read through serve_content, sent only when it changed, not
 * read back after the page's own save, which knows the stored body (the sent
 * one, the drift canary's, or the one read; an edit taken back after a save of
 * the other fields is no change), read again for a newer version, while the
 * editor is read only, after a save over one that sent no body, and when
 * the post's edit page opens again after its save, the read
 * that failed (a version loaded meanwhile waits for it), the server's
 * refusal of a body at the editor, what was typed or undone right before the
 * answer of a save or of „Újabb változat betöltése”, the refused body's
 * warning, asked again at each reading (research: DECISIONS R69 (D325)), a
 * version whose body
 * came empty, an image without an alternative text (POS-C03), and the notice
 * of what the server changed in the body of a save (editor.md §7.7). The picker and the image input
 * themselves are tested in `RecordPicker.test.tsx` and `ImageInput.test.tsx`,
 * and the body editor in `components/site-rich-text/`. What every resource
 * form shares is tested with the labels (`labels/LabelForm.test.tsx`,
 * `history/`), and the tabs in `FormTabs.test.tsx`. The rules are the server's
 * (`tests/requests/admin_posts_write.rs`, and `e2e/post-forms.spec.ts` against
 * backend3).
 */
import { QueryClient } from "@tanstack/react-query"
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import type { TiptapEditorHTMLElement } from "@tiptap/core"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { ContentNormalized } from "@/bindings/ContentNormalized"
import type { MeResponse } from "@/bindings/MeResponse"
import type { PostLinkResponse } from "@/bindings/PostLinkResponse"
import type { PostResponse } from "@/bindings/PostResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { refusal } from "@/test/labels-admin"

/** The server's today, which is never the test machine's. */
const TODAY = "2026-07-15"

/** An invented draft with every property. */
const DRAFT: PostResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  title: "Őszi hír",
  description: "Első sor\nMásodik sor",
  color: "#1E88E5",
  index_image: "/storage/posts_images/index/2a3b.png",
  images: ["/storage/posts_images/b.JPG", "/storage/posts_images/a.pdf"],
  label_ids: [2, 4],
  author_id: 8,
  author_name: "Alma szakkör",
  featured: false,
  date: "2026-10-24",
  published: false,
}

/** The live labels; 4 is in the trash, and its link stays on the draft. */
const LABELS = [
  { id: 2, name: "zene" },
  { id: 5, name: "sport" },
].map((label) => ({
  ...label,
  color: "#123456",
  version: "2026-11-30T08:00:00.000002Z",
}))

/** The live authors. */
const AUTHORS = [
  { id: 3, name: "Őz szakkör" },
  { id: 8, name: "Alma szakkör" },
].map((author) => ({
  ...author,
  description: null,
  image: null,
  version: "2026-11-30T08:00:00.000003Z",
}))

/** An invented writer: `edit posts` without `publish posts`. */
const ME: MeResponse = {
  pid: "8e4b1c27-6d95-4f3a-a0c8-2b7f9d1e5c46",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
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
  ...ME,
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

/**
 * The post's revisions, newest first.
 *
 * @param newest - the number of the newest one.
 * @returns the revisions from `newest` down to 1, the create.
 */
function revisionList(newest: number): readonly RevisionResponse[] {
  return Array.from({ length: newest }, (_, index) => newest - index).map(
    (revision_no) => ({
      revision_no,
      created_at: "2026-07-01T08:00:00Z",
      reason: revision_no === 1 ? "create" : "update",
      actor: { kind: "user", name: ME.name, active: true },
    })
  )
}

/** The post's two revisions, newest first. */
const REVISIONS = revisionList(2)

/** The post's stored body, as its body route serves it at first. */
const STORED_BODY = "<p>A tárolt szöveg</p>"

/**
 * The display copy of revision 1's body: what the sanitiser keeps, with two
 * equal neighbours that the editor's form joins (editor.md §6, §12.4).
 */
const BODY_COPY = "<p>Régi <strong>h</strong><strong>ír</strong></p>"

/** What the editor stores for {@link BODY_COPY}. */
const BODY_COPY_STORED = "<p>Régi <strong>hír</strong></p>"

/** The fields of revision 1, every one that the server sends. */
const REVISION_FIELDS: RevisionFieldsResponse = {
  revision_no: 1,
  fields: Object.entries({
    // A title that reads as a day: the history shows it as it was written.
    title: "2026-01-05",
    description: null,
    date: "2026-01-05",
    label_ids: [2, 5],
    author_id: 3,
    color: "#FDD835",
    index_image: "/storage/posts_images/index/0f1e.jpg",
    images: ["/storage/posts_images/2a3b.jpg"],
    featured: true,
    published: false,
    // The body as the server's sanitised display copy (editor.md §12.4),
    // which the panel shows in a frame, never in the admin's page.
    content: BODY_COPY,
  }).map(([name, value]) => ({ name, value, purged_ids: [] })),
}

const { save_and_back, save_and_edit, save_and_new } = hu.app.form
const { tabs, help } = hu.resources.posts
const { choose, replace, remove } = hu.app.form.image

/**
 * An invented image to upload, a new one for each test: a stored file stays
 * noted (`src/data-provider/stored-files.ts`), so a later test would not
 * upload the same `File` to the same post.
 */
let IMAGE: File

/**
 * The body of a save or a delete.
 *
 * @param body - the request's body: JSON, the parts of a create, or none.
 * @returns the parsed JSON, each part, with the file's name for a file, or
 *   `null` for a request without a body.
 */
function sentBody(body: unknown): unknown {
  // A delete sends no body.
  if (body === undefined || body === null) {
    return null
  }
  if (!(body instanceof FormData)) {
    return JSON.parse(String(body))
  }
  return Object.fromEntries(
    [...body].map(([name, part]) => [
      name,
      part instanceof File ? part.name : JSON.parse(part),
    ])
  )
}

/**
 * What the server answers for the address of `post` (`PostLink.test.tsx`
 * tests the field itself).
 *
 * @param post - the stored post.
 * @returns its public address, its preview link, or none for a draft without
 *   an author.
 */
function linkOf({ id, published, author_id }: PostResponse): PostLinkResponse {
  if (published) {
    return { kind: "public", url: `https://www.example.test/posts/${id}` }
  }
  const url = `https://www.example.test/posts/preview/${id}?token=Proba1`
  return { kind: "preview", url: author_id === null ? null : url }
}

/**
 * Mounts the admin at `entry` over a stub that answers `post` to every read
 * and save of a post.
 *
 * @param entry - the initial path.
 * @param options - `post`: the post, {@link DRAFT} by default, or a function
 *   that gives it for each answer; `me`: the signed-in account, {@link ME} by
 *   default; `refuse`: the answer to the first save, if it is refused;
 *   `hold`: what the answer to the first save waits for, nothing by default;
 *   `defaults`: the answer to the question for today's date, or a promise of
 *   it, {@link TODAY} by default; `revision`: the fields of every revision,
 *   {@link REVISION_FIELDS} by default; `revisions`: the post's revisions,
 *   newest first, {@link REVISIONS} by default; `body`: the answer of the post's body route for the stored
 *   body, which a save with `content` replaces, or a promise of it, which
 *   holds the read back until a test settles it; by default the
 *   `ContentResponse` of that body, which starts as {@link STORED_BODY}.
 * @returns the memory router, the query client, the saves received so far,
 *   each as its method and path and its {@link sentBody}, and the paths read.
 */
function mount(
  entry: string,
  {
    post = DRAFT,
    me = ME,
    refuse,
    hold,
    defaults = () => Response.json({ date: TODAY }),
    revision = REVISION_FIELDS,
    revisions = REVISIONS,
    body = (content) => Response.json({ content }),
  }: {
    readonly post?: PostResponse | (() => PostResponse)
    readonly me?: MeResponse
    readonly refuse?: () => Response
    readonly hold?: Promise<void>
    readonly defaults?: () => Response | Promise<Response>
    readonly revision?: RevisionFieldsResponse
    readonly revisions?: readonly RevisionResponse[]
    readonly body?: (content: string | null) => Response | Promise<Response>
  } = {}
) {
  const saves: [string, unknown][] = []
  const reads: string[] = []
  const current = () => (typeof post === "function" ? post() : post)
  // The stored body, which only a save that sends one changes.
  let storedBody: string | null = STORED_BODY
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname, searchParams } = new URL(
      String(input),
      "https://backend3.example"
    )
    /** One page of `rows`, or those that the `id` filter names. */
    const page = (rows: readonly { readonly id: number }[]) => {
      const ids = searchParams.getAll("id")
      const data = rows.filter(
        ({ id }) => ids.length === 0 || ids.includes(String(id))
      )
      return Response.json({ data, total: data.length })
    }
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const sent = sentBody(init?.body)
      saves.push([`${method} ${path}`, sent])
      if (saves.length === 1) {
        await hold
        if (refuse !== undefined) {
          return refuse()
        }
      }
      if (
        typeof sent === "object" &&
        sent !== null &&
        typeof (sent as { content?: unknown }).content === "string"
      ) {
        storedBody = (sent as { content: string }).content
      }
      return Response.json(current(), { status: path === "/posts" ? 201 : 200 })
    }
    reads.push(path)
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/posts/defaults":
        return defaults()
      case "/labels":
        return page(LABELS)
      case "/authors":
        return page(AUTHORS)
      case "/posts":
        return Response.json({ data: [current()], total: 1 })
      case "/posts/7":
        return Response.json(current())
      case "/posts/7/revisions":
        return Response.json({ data: revisions, total: revisions.length })
      case "/posts/7/revisions/1":
      case "/posts/7/revisions/2":
      case "/posts/7/revisions/3":
        // The same fields for each: the comparison is the panel's own test's.
        return Response.json({
          ...revision,
          revision_no: Number(path.at(-1)),
        })
      case "/posts/7/activity":
        return Response.json({ data: [], total: 0 })
      case "/posts/7/link":
        return Response.json(linkOf(current()))
      case "/posts/7/content":
        return body(storedBody)
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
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
  return { router, queryClient, saves, reads }
}

/** The title's input, once the form is on screen. */
const titleInput = () => screen.findByRole("textbox", { name: /^Cím/ })

/** The description's textarea. */
const descriptionInput = () =>
  screen.getByRole("textbox", { name: /^Rövid leírás/ })

/** The date's text field. */
const dateInput = () => screen.getByRole("textbox", { name: /^Dátum/ })

/** The colour's text field. */
const colorInput = () => screen.getByRole("textbox", { name: /^Szín/ })

/** The switches of the „Közzététel” tab, whether it is open or not. */
const switches = () => ({
  published: screen.getByRole("switch", {
    name: hu.enums.post_state.published,
    hidden: true,
  }),
  featured: screen.getByRole("switch", { name: "Kiemelt", hidden: true }),
})

/**
 * Opens the „Közzététel” tab once the form is on screen.
 *
 * @returns its switches.
 */
async function openPublishing(): Promise<ReturnType<typeof switches>> {
  await userEvent.click(
    await screen.findByRole("tab", { name: tabs.publishing })
  )
  return switches()
}

/** The label of the index image, whether its tab is open or not. */
const imageLabel = () =>
  within(
    screen.getByRole("group", { name: /^Indexkép/, hidden: true })
  ).getByText("Indexkép")

/**
 * A button of the index image's input, whether its tab is open or not.
 *
 * @param name - the button's text.
 */
const imageButton = (name: string) =>
  screen.getByRole("button", { name, hidden: true })

/** Chooses {@link IMAGE}, which works on a closed tab too. */
async function chooseImage(): Promise<void> {
  await userEvent.upload(
    screen.getByLabelText(/^Indexkép/, { selector: "input" }),
    IMAGE
  )
}

/** The button that opens the labels' popup. */
const labelsButton = () => screen.getByRole("button", { name: /^Címkék / })

/** The button that opens the author's popup. */
const authorButton = () => screen.getByRole("button", { name: /^Szerző / })

/**
 * The chosen labels or authors, in the order shown.
 *
 * @param name - the field's label.
 */
const picked = (name: string) =>
  within(screen.getByRole("list", { name }))
    .getAllByRole("listitem")
    .map((item) => item.textContent)

/**
 * Chooses a record of a picker's popup.
 *
 * @param button - the picker's button.
 * @param name - the record's name.
 */
async function pick(button: HTMLElement, name: string): Promise<void> {
  await userEvent.click(button)
  await userEvent.click(await screen.findByRole("option", { name }))
  await userEvent.keyboard("{Escape}")
  await waitFor(() => {
    expect(screen.queryByRole("option")).toBeNull()
  })
}

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/** The name of the button that loads revision 1 into the form. */
const LOAD_FIRST = "Visszaállítás erre a változatra: 1. változat"

/**
 * The two forms of the notice's line about the switches that a loaded
 * revision left as they are (ADR 0063): for one switch, and for several.
 */
const KEPT_FORMS = hu.history.revert.kept.split(" |||| ")

/**
 * That line, as the notice shows it.
 *
 * @param fields - the labels that it names, in the form's order.
 * @returns the line, in the singular for one label.
 */
const keptNotice = (...fields: readonly string[]) =>
  String(KEPT_FORMS[fields.length === 1 ? 0 : 1]).replace(
    "%{fields}",
    fields.join(", ")
  )

/**
 * Matches that line, whichever switches it names.
 *
 * @param content - the text of an element.
 * @returns whether it is the line, in either form.
 */
const KEPT = (content: string) =>
  KEPT_FORMS.some((form) =>
    content.startsWith(form.slice(0, form.indexOf("%{")))
  )

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
  IMAGE = new File(["x"], "kep.png", { type: "image/png" })
})

describe("creating a post", () => {
  it("has the four tabs, and the properties with their help texts on the first", async () => {
    mount("/admin/posts/create")
    expect(
      await screen.findByRole("heading", { name: "Bejegyzés létrehozása" })
    ).toBeInTheDocument()
    expect(
      (await screen.findAllByRole("tab")).map((tab) => tab.textContent)
    ).toEqual([tabs.properties, tabs.content, tabs.images, tabs.publishing])

    expect(await titleInput()).toBeRequired()
    // A textarea keeps the line breaks of a stored description.
    expect(descriptionInput().tagName).toBe("TEXTAREA")
    expect(descriptionInput()).not.toBeRequired()
    expect(descriptionInput()).toHaveAccessibleDescription(help.description)
    expect(dateInput()).toBeRequired()
    expect(dateInput()).toHaveAccessibleDescription(help.date)
    expect(labelsButton()).toHaveAccessibleDescription(help.labels)
    expect(authorButton()).toHaveAccessibleDescription(help.author)
    expect(colorInput()).toBeRequired()
    expect(colorInput()).toHaveAccessibleDescription(help.color)

    const open = async (name: string) => {
      await userEvent.click(screen.getByRole("tab", { name }))
      return within(screen.getByRole("tabpanel", { name }))
    }
    // The server's create takes no body: it is written on the edit page.
    const content = await open(tabs.content)
    expect(
      await content.findByText(hu.resources.posts.content.after_create)
    ).toBeVisible()
    expect(content.queryByRole("textbox")).toBeNull()
    const images = await open(tabs.images)
    const button = await images.findByRole("button", { name: choose })
    expect(button).toBeVisible()
    expect(button).toHaveAccessibleDescription(help.index_image)
    // SHR-07. The button has no state for it, so the help text says it too.
    expect(imageLabel()).toHaveTextContent(/^Indexkép \*$/)
    expect(help.index_image).toContain("Kötelező")
  })

  it("opens with the server's today and saves it, without a write before", async () => {
    const { router, saves } = mount("/admin/posts/create")
    await userEvent.type(await titleInput(), "Nyári hír")
    expect(dateInput()).toHaveValue("2026. 07. 15.")
    await pick(labelsButton(), "zene")
    await pick(labelsButton(), "sport")
    await pick(authorButton(), "Őz szakkör")
    expect(picked("Címkék")).toEqual(["sport", "zene"])
    await userEvent.type(colorInput(), "#1E88E5")
    await chooseImage()
    expect(saves).toEqual([])
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts")
    })
    expect(saves).toEqual([
      [
        "POST /posts",
        {
          fields: {
            title: "Nyári hír",
            description: null,
            date: "2026-07-15",
            label_ids: [2, 5],
            author_id: 3,
            color: "#1E88E5",
            featured: false,
            published: false,
          },
          file: "kep.png",
        },
      ],
    ])
  })

  it.each([
    ["is refused", refusal(503, "server_busy")],
    ["is no day", () => Response.json({ date: "ma" })],
  ])(
    "opens without a date when the answer %s, and keeps what is typed",
    async (_what, defaults) => {
      // ra-core logs the rejected call, which the test setup would fail for.
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const { queryClient, saves, reads } = mount("/admin/posts/create", {
        defaults,
      })
      await userEvent.type(await titleInput(), "Nyári hír")
      expect(dateInput()).toHaveValue("")
      // What react-query does when the window gets the focus again.
      await act(() => queryClient.refetchQueries({ stale: true }))
      expect(await titleInput()).toHaveValue("Nyári hír")
      expect(reads.filter((path) => path === "/posts/defaults")).toHaveLength(1)
      await userEvent.type(dateInput(), "2026. 8. 1.")
      await userEvent.type(colorInput(), "#1E88E5")
      await chooseImage()
      await click(save_and_back)
      await waitFor(() => {
        expect(saves).toEqual([
          [
            "POST /posts",
            {
              fields: expect.objectContaining({ date: "2026-08-01" }),
              file: "kep.png",
            },
          ],
        ])
      })
    }
  )

  it("fills in the server's today again for the next post of „Mentés és új”, which may be another day by then", async () => {
    // The server's Budapest day: midnight passes while the first post is
    // typed (ADR 0018 §1.3).
    const days = [TODAY, "2026-07-16"]
    const { saves, reads } = mount("/admin/posts/create", {
      defaults: () => Response.json({ date: days.shift() ?? "2026-07-17" }),
    })
    expect(await titleInput()).toHaveValue("")
    expect(dateInput()).toHaveValue("2026. 07. 15.")
    await userEvent.type(await titleInput(), "Nyári hír")
    await userEvent.clear(dateInput())
    await userEvent.type(dateInput(), "2026. 8. 1.")
    await pick(labelsButton(), "zene")
    await userEvent.type(colorInput(), "#1E88E5")
    await chooseImage()
    await click(save_and_new)
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("")
    })
    expect(saves).toEqual([
      [
        "POST /posts",
        {
          fields: expect.objectContaining({
            date: "2026-08-01",
            label_ids: [2],
            author_id: null,
          }),
          file: "kep.png",
        },
      ],
    ])
    // The next post needs an image of its own.
    expect(imageButton(choose)).toBeInTheDocument()
    expect(dateInput()).toHaveValue("2026. 07. 16.")
    expect(reads.filter((path) => path === "/posts/defaults")).toHaveLength(2)
    expect(screen.queryByRole("list", { name: "Címkék" })).toBeNull()
  })

  it("opens the next post's form of „Mentés és új” only once the server has said which day it is", async () => {
    let answer: (response: Response) => void = () => undefined
    const answers = [
      Promise.resolve(Response.json({ date: TODAY })),
      new Promise<Response>((resolve) => {
        answer = resolve
      }),
    ]
    mount("/admin/posts/create", {
      defaults: () =>
        answers.shift() ?? Promise.reject(new Error("asked again")),
    })
    await userEvent.type(await titleInput(), "Nyári hír")
    await userEvent.type(colorInput(), "#1E88E5")
    await chooseImage()
    await click(save_and_new)
    // The saved form's day is no answer for the new one.
    await waitFor(() => {
      expect(screen.queryByRole("textbox", { name: /^Cím/ })).toBeNull()
    })
    answer(Response.json({ date: "2026-07-16" }))
    expect(await titleInput()).toHaveValue("")
    expect(dateInput()).toHaveValue("2026. 07. 16.")
  })

  it("opens the „Képek” tab when only the image is missing", async () => {
    // POS-H13.
    const { saves } = mount("/admin/posts/create")
    await userEvent.type(await titleInput(), "Nyári hír")
    await userEvent.type(colorInput(), "#1E88E5")
    await click(save_and_back)
    await waitFor(() => {
      expect(imageButton(choose)).toHaveFocus()
    })
    expect(imageButton(choose)).toBeVisible()
    expect(imageButton(choose)).toHaveAccessibleDescription(
      `${help.index_image} ${hu.ra.validation.required}`
    )
    expect(saves).toEqual([])
  })

  it("shows the server's refusal of the image at its input and keeps the form", async () => {
    const { router, saves } = mount("/admin/posts/create", {
      refuse: refusal(422, "image_corrupt", "file", { format: "PNG" }),
    })
    await userEvent.type(await titleInput(), "Nyári hír")
    await userEvent.type(colorInput(), "#1E88E5")
    await chooseImage()
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(() => {
      expect(imageButton(replace)).toBeVisible()
    })
    expect(imageButton(replace)).toBeInvalid()
    expect(
      await screen.findByRole("tab", { selected: true })
    ).toHaveTextContent(tabs.images)
    // Nothing was saved, so the same page saves again.
    expect(router.state.location.pathname).toBe("/admin/posts/create")
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual(saves[0])
  })

  it("refuses an empty title, date, colour and image without a request, from any tab", async () => {
    const { saves } = mount("/admin/posts/create")
    await titleInput()
    await userEvent.clear(dateInput())
    await userEvent.click(screen.getByRole("tab", { name: tabs.content }))
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      4
    )
    await waitFor(async () => {
      expect(await titleInput()).toHaveFocus()
    })
    expect(saves).toEqual([])
  })

  it("refuses a text that is no day", async () => {
    const { saves } = mount("/admin/posts/create")
    await userEvent.type(await titleInput(), "Nyári hír")
    await userEvent.clear(dateInput())
    await userEvent.type(dateInput(), "holnap")
    await userEvent.type(colorInput(), "#1E88E5")
    await click(save_and_back)
    await waitFor(() => {
      expect(dateInput()).toHaveAccessibleDescription(
        `${help.date} ${hu.app.form.invalid_day}`
      )
    })
    expect(saves).toEqual([])
  })
})

describe("editing a draft", () => {
  it("shows its properties, and saves them without the rest of the record", async () => {
    const { saves, reads } = mount("/admin/posts/7")
    expect(await titleInput()).toHaveValue(DRAFT.title)
    // It has its date, so nobody asks for today's.
    expect(reads).not.toContain("/posts/defaults")
    expect(descriptionInput()).toHaveValue(DRAFT.description)
    expect(dateInput()).toHaveValue("2026. 10. 24.")
    expect(colorInput()).toHaveValue(DRAFT.color)
    await waitFor(() => {
      expect(picked("Címkék")).toEqual(["#4 (lomtárban vagy törölve)", "zene"])
      expect(picked("Szerző")).toEqual(["Alma szakkör"])
    })
    await userEvent.clear(descriptionInput())
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          {
            title: DRAFT.title,
            description: null,
            date: "2026-10-24",
            // With the label in the trash, whose link stays (ADR 0011 §3).
            label_ids: [2, 4],
            author_id: 8,
            color: DRAFT.color,
            // As stored: a writer's switches are disabled, and their values
            // are still sent.
            featured: DRAFT.featured,
            published: false,
            index_image: DRAFT.index_image,
            images: DRAFT.images,
            version: DRAFT.version,
          },
        ],
      ])
    })
  })

  it("replaces the index image with the save, and cannot remove it", async () => {
    // POS-F02, POS-H13.
    const address = "/storage/posts_images/index/4c5d.png"
    let post = DRAFT
    const { saves } = mount("/admin/posts/7", { post: () => post })
    await userEvent.type(await titleInput(), "!")
    await userEvent.click(screen.getByRole("tab", { name: tabs.images }))
    expect(
      await screen.findByRole("img", { name: hu.app.form.image.current })
    ).toHaveAttribute("src", DRAFT.index_image)
    expect(screen.queryByRole("button", { name: remove })).toBeNull()
    await chooseImage()
    expect(saves).toEqual([])
    post = { ...DRAFT, index_image: address }
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "POST /posts/7/index_image",
          { fields: { version: DRAFT.version }, file: "kep.png" },
        ],
        [
          "PUT /posts/7",
          expect.objectContaining({
            title: `${DRAFT.title}!`,
            index_image: address,
          }),
        ],
      ])
    })
  })

  it("adds a gallery image and takes one out with the save, and keeps a file that is no image", async () => {
    // POS-F02; ADR 0015 §6.
    const address = "/storage/posts_images/4c5d.png"
    let post = DRAFT
    const { saves } = mount("/admin/posts/7", { post: () => post })
    await titleInput()
    await userEvent.click(screen.getByRole("tab", { name: tabs.images }))
    const gallery = within(screen.getByRole("group", { name: "Galéria" }))
    expect(gallery.getByRole("link", { name: "a.pdf" })).toBeVisible()
    await userEvent.upload(
      screen.getByLabelText("Galéria", { selector: "input" }),
      IMAGE
    )
    await click("Eltávolítás: 1. kép")
    expect(saves).toEqual([])
    post = { ...DRAFT, images: [...DRAFT.images, address] }
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "POST /posts/7/images",
          { fields: { version: DRAFT.version }, file: "kep.png" },
        ],
        [
          "PUT /posts/7",
          expect.objectContaining({ images: [DRAFT.images[1], address] }),
        ],
      ])
    })
  })

  it("asks for an image at the next save of one that came without", async () => {
    const { saves } = mount("/admin/posts/7", {
      post: { ...DRAFT, index_image: null },
    })
    await titleInput()
    await click(save_and_edit)
    await waitFor(() => {
      expect(imageButton(choose)).toHaveFocus()
    })
    expect(imageButton(choose)).toBeInvalid()
    expect(saves).toEqual([])
  })

  it("keeps the labels and the author that were changed when the post is read again", async () => {
    const { queryClient, saves, reads } = mount("/admin/posts/7")
    await titleInput()
    await pick(labelsButton(), "sport")
    await userEvent.click(
      await screen.findByRole("button", { name: "„Alma szakkör” levétele" })
    )
    const before = reads.filter((path) => path === "/posts/7").length
    // What react-query does when the window gets the focus again.
    await act(() => queryClient.refetchQueries({ stale: true }))
    expect(reads.filter((path) => path === "/posts/7").length).toBeGreaterThan(
      before
    )
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({ label_ids: [2, 4, 5], author_id: null }),
        ],
      ])
    })
  })

  it("opens one without a date with today's, and writes it only with a save", async () => {
    // ADR 0018 §1.3: an imported draft may have no date.
    const { queryClient, saves } = mount("/admin/posts/7", {
      post: { ...DRAFT, date: null },
    })
    await titleInput()
    await accessChecksAnswered(queryClient)
    expect(dateInput()).toHaveValue("2026. 07. 15.")
    expect(saves).toEqual([])
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /posts/7", expect.objectContaining({ date: "2026-07-15" })],
      ])
    })
  })

  it("loads a revision from the history, and a writer saves it as a revert", async () => {
    // The revision is a featured one. Its switch stays as stored (ADR 0063),
    // so a writer, who may not change it, can save the old version.
    const { saves } = mount("/admin/posts/7")
    await click(hu.history.title)
    // The days of both revisions, in the Hungarian form, and their titles.
    expect(
      await screen.findAllByRole("cell", { name: "2026. 01. 05." })
    ).toHaveLength(2)
    expect(screen.getAllByRole("cell", { name: "2026-01-05" })).toHaveLength(2)
    // The body's display copy stands in a frame, once for the two equal
    // versions: no element of it is in the page.
    const { content } = hu.resources.posts.fields
    const versions = within(screen.getByRole("region", { name: content }))
    expect(versions.getByText(hu.history.body.same)).toBeVisible()
    const frame = versions.getByTitle<HTMLIFrameElement>(
      hu.history.body.frame
        .replace("%{field}", content)
        .replace("%{number}", "2")
        .replace("%{site}", hu.editor.preview.frontend2)
    )
    expect(frame.srcdoc).toContain(BODY_COPY)
    expect(screen.queryByText("hír", { selector: "strong" })).toBeNull()
    expect(screen.queryByRole("rowheader", { name: content })).toBeNull()
    await click(LOAD_FIRST)
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("2026-01-05")
    })
    expect(dateInput()).toHaveValue("2026. 01. 05.")
    await waitFor(() => {
      expect(picked("Címkék")).toEqual(["sport", "zene"])
      expect(picked("Szerző")).toEqual(["Őz szakkör"])
    })
    // Only the switch that the revision had otherwise, in the singular.
    const kept = screen.getByText(keptNotice("Kiemelt"))
    expect(kept).toBeVisible()
    expect(kept).toHaveTextContent(/^Ez a mező a betöltött változatban /)
    expect(switches().featured).not.toBeChecked()
    await click(save_and_edit)
    // The form loads the body's copy with the other fields, in the editor's
    // form, which the save sends (editor.md §12.4).
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          {
            title: "2026-01-05",
            description: null,
            date: "2026-01-05",
            label_ids: [2, 5],
            author_id: 3,
            color: "#FDD835",
            featured: false,
            published: false,
            index_image: "/storage/posts_images/index/0f1e.jpg",
            images: ["/storage/posts_images/2a3b.jpg"],
            content: BODY_COPY_STORED,
            revert_of: 1,
            version: DRAFT.version,
          },
        ],
      ])
    })
  })

  it("offers the body as the old admin had stored it as a file, and says that nobody checked it", async () => {
    mount("/admin/posts/7", {
      revisions: revisionList(3).map((revision) => ({
        ...revision,
        ...(revision.revision_no === 3
          ? {}
          : {
              reason: revision.revision_no === 1 ? "import_original" : "import",
              actor: { kind: "import" },
            }),
      })),
    })
    await click(hu.history.title)
    // editor.md §12.3: of that version only, by a plain link.
    const link = await screen.findByRole("link", {
      name: hu.history.original.download_for.replace("%{number}", "1"),
    })
    expect(link).toHaveAttribute("href", "/api/admin/posts/7/revisions/1/raw")
    // An error answer must not take the page's place.
    expect(link).toHaveAttribute("download", "")
    expect(link).toHaveTextContent(/nem ellenőrzött/)
    expect(document.querySelectorAll("a[href*='/raw']")).toHaveLength(1)
  })

  it("does not say that an imported post's original equals what the import made of it", async () => {
    // The panel's first pair for a post that nobody has saved since: the
    // display copies are equal, the stored bodies are not.
    mount("/admin/posts/7", {
      revisions: revisionList(2).map((revision) => ({
        ...revision,
        reason: revision.revision_no === 1 ? "import_original" : "import",
        actor: { kind: "import" },
      })),
    })
    await click(hu.history.title)
    const versions = within(
      await screen.findByRole("region", {
        name: hu.resources.posts.fields.content,
      })
    )
    expect(versions.getByText(hu.history.body.same)).toBeVisible()
    expect(
      versions.getByText(hu.history.body.converted.replace("%{number}", "1"))
    ).toBeVisible()
  })

  it("has „Törlés”, which asks first and leads back to the list", async () => {
    const { router, saves } = mount("/admin/posts/7")
    const button = { name: hu.ra.action.delete }
    await userEvent.click(await screen.findByRole("button", button))
    await userEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", button)
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts")
    })
    // The trash step states no version (ADR 0064 §4).
    expect(saves).toEqual([["DELETE /posts/7", null]])
  })
})

/**
 * Opens the „Tartalom” tab once the form is on screen.
 *
 * @returns the body editor's editing surface, once the body is read.
 */
async function openBody(): Promise<HTMLElement> {
  await userEvent.click(await screen.findByRole("tab", { name: tabs.content }))
  return screen.findByRole("textbox", {
    name: hu.resources.posts.fields.content,
  })
}

/** Turns the body's first block into a heading with the toolbar. */
async function makeHeading(): Promise<void> {
  await click(hu.editor.toolbar.heading.replace("%{level}", "2"))
}

/**
 * How many times the page read the post's body.
 *
 * @param reads - the paths read, from {@link mount}.
 */
const bodyReads = (reads: readonly string[]) =>
  reads.filter((path) => path === "/posts/7/content").length

describe("the body on the „Tartalom” tab (POS-C02)", () => {
  /** The notice of a save of {@link DRAFT} whose body the server changed. */
  const CHANGED = hu.editor.changed.title.replace("%{name}", DRAFT.title)

  it("shows the stored body that serve_content answers, and a save of the other fields sends none", async () => {
    const { saves, reads } = mount("/admin/posts/7")
    await userEvent.type(await titleInput(), "!")
    const body = await openBody()
    expect(body).toHaveTextContent("A tárolt szöveg")
    expect(body).toHaveAttribute("contenteditable", "true")
    expect(body).toHaveAccessibleDescription(help.content)
    expect(bodyReads(reads)).toBe(1)
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    expect(saves[0]?.[1]).not.toHaveProperty("content")
  })

  it("is previewed as the live site shows a post", async () => {
    mount("/admin/posts/7")
    await openBody()
    await userEvent.click(
      screen.getByRole("tab", { name: hu.editor.preview.preview })
    )
    await click(hu.editor.preview.angular)
    const frame = screen.getByTitle<HTMLIFrameElement>(
      hu.editor.preview.frame.replace("%{site}", hu.editor.preview.angular)
    )
    // Its box is wider than that of a page (editor.md §12.1).
    expect(
      new DOMParser()
        .parseFromString(frame.srcdoc, "text/html")
        .querySelector("verseghy-posts article")?.textContent
    ).toBe("A tárolt szöveg")
  })

  it("saves a changed body with the post, shows the saved version without reading it again, and holds no change after it", async () => {
    // Each save stores a new version, as the server's does.
    // The stub answers after `mount` has returned, so `saves` is set.
    const { saves, reads } = mount("/admin/posts/7", {
      post: () => ({
        ...DRAFT,
        version: `2026-12-20T10:00:00.00000${saves.length}Z`,
      }),
    })
    const body = await openBody()
    await makeHeading()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({ content: "<h2>A tárolt szöveg</h2>" }),
        ],
      ])
    })
    // The save moves the version, and knows the body that it stored: the
    // editor stays as it is, and may be changed at once.
    await screen.findByText(hu.ra.notification.updated.split(" |||| ")[0])
    expect(body.querySelector("h2")).toHaveTextContent("A tárolt szöveg")
    expect(body).toHaveAttribute("contenteditable", "true")
    expect(bodyReads(reads)).toBe(1)
    // What was saved is the stored body now: the next save sends none.
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).not.toHaveProperty("content")
    expect(bodyReads(reads)).toBe(1)
  })

  it("shows the body that the server stored in place of the sent one, without reading it", async () => {
    // The drift canary (ADR 0013 §5): the answer names the stored body.
    const stored = "<p>A kiszolgáló szövege</p>"
    const { saves, reads } = mount("/admin/posts/7", {
      post: () => ({
        ...DRAFT,
        version: `2026-12-20T10:00:00.00000${saves.length}Z`,
        ...(saves.length > 0 && {
          normalized: { content: stored, rules: [], removals: [] },
        }),
      }),
    })
    const body = await openBody()
    await makeHeading()
    await click(save_and_edit)
    await waitFor(() => {
      expect(body.querySelector("h2")).toBeNull()
    })
    expect(body).toHaveTextContent("A kiszolgáló szövege")
    expect(bodyReads(reads)).toBe(1)
    // Said also when no rule of the server counted the change.
    expect(await screen.findByText(CHANGED)).toBeVisible()
    // The stored body is the form's: the next save sends none.
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).not.toHaveProperty("content")
  })

  /** An answer's drift canary that took one element out of the body. */
  const canary = (
    content: string
  ): { readonly normalized: ContentNormalized } => ({
    normalized: {
      content,
      rules: [{ rule: "element_removed", count: 1 }],
      removals: [
        { rule: "element_removed", element: "svg", attribute: null, count: 1 },
      ],
    },
  })

  it("tells once what the server changed in the saved body, which no undo brings back", async () => {
    const { saves } = mount("/admin/posts/7", {
      post: () => ({
        ...DRAFT,
        version: `2026-12-20T10:00:00.00000${saves.length}Z`,
        ...(saves.length === 1 && canary("<p>A kiszolgáló szövege</p>")),
      }),
    })
    const body = await openBody()
    await makeHeading()
    await click(save_and_edit)
    expect(await screen.findByText(CHANGED)).toBeVisible()
    expect(
      screen.getByText(
        hu.editor.changed.rules.element_removed.replace("%{count}", "1")
      )
    ).toBeVisible()
    await waitFor(() => {
      expect(body).toHaveTextContent("A kiszolgáló szövege")
    })
    // Undo starts anew at the stored body: neither the heading nor the text
    // that was sent comes back.
    const editor = (body as TiptapEditorHTMLElement).editor!
    act(() => {
      expect(editor.commands.undo()).toBe(false)
    })
    expect(body.innerHTML).toContain("<p>A kiszolgáló szövege</p>")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).not.toHaveProperty("content")
    // The second save, which changed nothing, neither adds nor closes one.
    expect(screen.getAllByText(CHANGED)).toHaveLength(1)
  })

  it("sends the body before the save as a change once the server has stored another, when somebody typed meanwhile", async () => {
    let answer = () => {}
    const { saves } = mount("/admin/posts/7", {
      hold: new Promise((resolve) => {
        answer = resolve
      }),
      post: () => ({
        ...DRAFT,
        version: `2026-12-20T10:00:00.00000${saves.length}Z`,
        ...(saves.length === 1 && canary("<p>A kiszolgáló szövege</p>")),
      }),
    })
    const body = await openBody()
    const editor = (body as TiptapEditorHTMLElement).editor!
    await makeHeading()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    act(() => {
      editor.commands.insertContent("!")
    })
    answer()
    expect(await screen.findByText(CHANGED)).toBeVisible()
    // What was typed during the save stays in the editor.
    expect(body).toHaveTextContent("A tárolt szöveg!")
    act(() => {
      while (editor.commands.undo()) {
        // Back to the body that was stored before the save.
      }
    })
    expect(body.innerHTML).toContain("<p>A tárolt szöveg</p>")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).toMatchObject({ content: STORED_BODY })
  })

  describe("changed right before an answer", () => {
    // Nothing here depends on the speed of the machine: the clock stands
    // still unless a test moves it, so what was typed never gets the time to
    // reach the form by itself.
    afterEach(() => {
      vi.useRealTimers()
    })

    /** Lets everything happen that waits for no moment to pass. */
    async function settle(): Promise<void> {
      for (let turn = 0; turn < 20; turn += 1) {
        await act(() => vi.advanceTimersByTimeAsync(0))
      }
    }

    /** Presses a button of the page. */
    const press = (name: string) =>
      fireEvent.click(screen.getByRole("button", { name }))

    /**
     * Types at the end of the body, which has the focus, one letter after
     * another.
     *
     * @param body - the editing surface.
     * @param letters - what is typed.
     */
    function typeLetters(body: HTMLElement, letters: string): void {
      const editor = (body as TiptapEditorHTMLElement).editor!
      act(() => editor.view.focus())
      for (const letter of letters) {
        act(() => {
          editor.commands.insertContent(letter)
        })
      }
    }

    /** Takes the last change of the body back, as Ctrl+Z in the text does. */
    function undo(body: HTMLElement): void {
      const editor = (body as TiptapEditorHTMLElement).editor!
      act(() => {
        expect(editor.commands.undo()).toBe(true)
      })
    }

    /**
     * Opens the body of a post whose first save waits for its answer, and
     * stops the clock.
     *
     * @param options - `drifted`: whether the server stores another body than
     *   the sent one; `refuse`: the answer, if it refuses the first save.
     * @returns the saves, the editing surface, and what lets the answer come.
     */
    async function openHeld({
      drifted = false,
      refuse,
    }: {
      readonly drifted?: boolean
      readonly refuse?: () => Response
    } = {}) {
      let answer = () => {}
      const { saves } = mount("/admin/posts/7", {
        hold: new Promise((resolve) => {
          answer = resolve
        }),
        refuse,
        post: () => ({
          ...DRAFT,
          version: `2026-12-20T10:00:00.00000${saves.length}Z`,
          ...(drifted &&
            saves.length === 1 &&
            canary("<p>A kiszolgáló szövege</p>")),
        }),
      })
      const body = await openBody()
      vi.useFakeTimers()
      return {
        saves,
        body,
        answer: async () => {
          answer()
          await settle()
        },
      }
    }

    it("stays when the server has stored another body than the one that was sent", async () => {
      const { saves, body, answer } = await openHeld({ drifted: true })
      typeLetters(body, "e")
      press(save_and_edit)
      await settle()
      expect(saves.map(([, sent]) => sent)).toEqual([
        expect.objectContaining({ content: "<p>A tárolt szövege</p>" }),
      ])
      typeLetters(body, "k!")
      await answer()
      expect(screen.getByText(CHANGED)).toBeVisible()
      expect(body).toHaveTextContent("A tárolt szövegek!")
      press(save_and_edit)
      await settle()
      expect(saves[1]?.[1]).toMatchObject({
        content: "<p>A tárolt szövegek!</p>",
      })
    })

    it.each([
      ["at once, and the server stores the sent body", 0, false],
      ["at once, and the server stores another body", 0, true],
      ["a second later, and the server stores the sent body", 1_000, false],
      ["a second later, and the server stores another body", 1_000, true],
    ])(
      "stays when it takes back what is being saved, %s",
      async (_name, pause, drifted) => {
        const { saves, body, answer } = await openHeld({ drifted })
        typeLetters(body, "X")
        press(save_and_edit)
        await settle()
        expect(saves[0]?.[1]).toMatchObject({
          content: "<p>A tárolt szövegX</p>",
        })
        await act(() => vi.advanceTimersByTimeAsync(pause))
        undo(body)
        await answer()
        expect(body.textContent).toBe("A tárolt szöveg")
        press(save_and_edit)
        await settle()
        expect(saves[1]?.[1]).toMatchObject({ content: STORED_BODY })
      }
    )

    it("is no change when it takes back what a refused save sent", async () => {
      const { saves, body, answer } = await openHeld({
        refuse: refusal(503, "server_busy"),
      })
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      typeLetters(body, "X")
      press(save_and_edit)
      await settle()
      undo(body)
      await answer()
      expect(body.textContent).toBe("A tárolt szöveg")
      press(save_and_edit)
      await settle()
      expect(saves).toHaveLength(2)
      expect(saves[1]?.[1]).not.toHaveProperty("content")
    })

    it("has the refusal under it, also when somebody typed on during the save", async () => {
      // The refusal is about a part of the body, which the change need not
      // have touched (docs/design/editor.md §4.5).
      const { body, answer } = await openHeld({
        refuse: refusal(422, "content_too_large", "content", {
          limit: 2_097_152,
          actual: 3_145_728,
          measured: "input",
        }),
      })
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      typeLetters(body, "e")
      press(save_and_edit)
      await settle()
      typeLetters(body, "k!")
      await answer()
      expect(body).toHaveAccessibleDescription(
        `${help.content} A tartalom túl nagy (3 MB): legfeljebb 2 MB lehet.`
      )
      expect(body).toHaveTextContent("A tárolt szövegek!")
    })

    it("is no change when it comes and goes during a save that sent no body", async () => {
      const { saves, body, answer } = await openHeld()
      press(save_and_edit)
      await settle()
      typeLetters(body, "X")
      undo(body)
      await answer()
      expect(body.textContent).toBe("A tárolt szöveg")
      press(save_and_edit)
      await settle()
      expect(saves).toHaveLength(2)
      for (const [, sent] of saves) {
        expect(sent).not.toHaveProperty("content")
      }
    })

    it("goes with the rest of the form when „Újabb változat betöltése” shows the newer version", async () => {
      let post: PostResponse = DRAFT
      let answer = () => {}
      const newer = new Promise<Response>((resolve) => {
        answer = () => resolve(Response.json({ content: "<p>Más szövege</p>" }))
      })
      const { saves } = mount("/admin/posts/7", {
        post: () => post,
        refuse: refusal(409, "record_changed"),
        body: (content) =>
          post === DRAFT ? Response.json({ content }) : newer,
      })
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const body = await openBody()
      vi.useFakeTimers()
      typeLetters(body, "e")
      press(save_and_edit)
      await settle()
      // Another person's save, which this one was refused for.
      post = { ...DRAFT, version: "2026-11-30T08:00:00.000009Z" }
      press(hu.app.form.stale_save.load)
      typeLetters(body, "k!")
      await settle()
      // The newer version is in the form, and its body takes a while.
      expect(body).toHaveAttribute("contenteditable", "false")
      await act(() => vi.advanceTimersByTimeAsync(1_000))
      answer()
      await settle()
      expect(body.textContent).toBe("Más szövege")
      press(save_and_edit)
      await settle()
      expect(saves).toHaveLength(2)
      expect(saves[1]?.[1]).not.toHaveProperty("content")
    })
  })

  it("tells it after „Mentés és vissza” too, when the form has gone", async () => {
    const { router, saves } = mount("/admin/posts/7", {
      post: () => ({
        ...DRAFT,
        ...(saves.length > 0 && canary("<p>A kiszolgáló szövege</p>")),
      }),
    })
    await openBody()
    await makeHeading()
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts")
    })
    expect(await screen.findByText(CHANGED)).toBeVisible()
  })

  it("tells it of the save that caused it alone: not of a refused one, another person's version or a loaded version", async () => {
    let post: PostResponse = DRAFT
    const { queryClient, saves } = mount("/admin/posts/7", {
      post: () => post,
      refuse: refusal(409, "record_changed"),
    })
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const body = await openBody()
    // Another person's save, which this page reads.
    post = { ...DRAFT, version: "2026-11-30T08:00:00.000009Z" }
    await act(() => queryClient.refetchQueries({ stale: true }))
    await waitFor(() => {
      expect(body).toHaveAttribute("contenteditable", "true")
    })
    await click(hu.history.title)
    await click(LOAD_FIRST)
    await waitFor(() => {
      expect(body).toHaveTextContent("Régi hír")
    })
    await click(save_and_edit)
    const conflict = await screen.findByTestId("stale-save")
    expect(screen.queryByText(CHANGED)).toBeNull()
    // The answer of the save over the newer version.
    post = {
      ...DRAFT,
      version: "2026-11-30T08:00:00.000010Z",
      ...canary("<p>Régi</p>"),
    }
    await userEvent.click(
      within(conflict).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    expect(await screen.findByText(CHANGED)).toBeVisible()
    expect(saves[1]?.[1]).toMatchObject({
      content: BODY_COPY_STORED,
      overwrite: true,
    })
    await waitFor(() => {
      expect(body.textContent).toBe("Régi")
    })
  })

  it("holds back a changed body with an image without a text from any tab, and saves the other fields of an unchanged one", async () => {
    // An imported body (POS-C03; editor.md §9, "Images without alt").
    const image = '<p><img src="/storage/uploads/kep.jpg"></p>'
    const { saves } = mount("/admin/posts/7", {
      body: () => Response.json({ content: `<p>Szöveg</p>${image}` }),
    })
    await userEvent.type(await titleInput(), "!")
    await openBody()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    expect(saves[0]?.[1]).toMatchObject({ title: `${DRAFT.title}!` })
    expect(saves[0]?.[1]).not.toHaveProperty("content")

    await makeHeading()
    await userEvent.click(screen.getByRole("tab", { name: tabs.properties }))
    await click(save_and_edit)
    const badge = screen.getByRole("button", {
      name: hu.editor.image.alt_missing,
      hidden: true,
    })
    await waitFor(() => {
      expect(badge).toHaveFocus()
    })
    expect(
      screen.getByText(hu.editor.image.alt_required.replace("%{numbers}", "1."))
    ).toBeVisible()
    expect(saves).toHaveLength(1)
  })

  it("reads the body when the post's edit page opens again after its save, at the saved version", async () => {
    // A note of the save serves only the form that made it: an edit page
    // that opens reads the body, as it always does (editor.md §4.5).
    const { router, saves, reads } = mount("/admin/posts/7", {
      post: () => ({
        ...DRAFT,
        version: `2026-12-20T10:00:00.00000${saves.length}Z`,
      }),
    })
    await openBody()
    await makeHeading()
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts")
    })
    expect(saves).toEqual([
      [
        "PUT /posts/7",
        expect.objectContaining({ content: expect.any(String) }),
      ],
    ])
    expect(bodyReads(reads)).toBe(1)
    // The list replaces the edit page once it is read: until then the
    // router's transition keeps the edit page, and its editor, on screen.
    await waitFor(() => {
      expect(
        screen.queryByRole("textbox", {
          name: hu.resources.posts.fields.content,
        })
      ).toBeNull()
    })
    expect(reads).toContain("/posts")
    // The same version as the save answered: nobody saved since.
    await act(() => router.navigate("/admin/posts/7"))
    const body = await openBody()
    await waitFor(() => {
      expect(bodyReads(reads)).toBe(2)
    })
    expect(body.querySelector("h2")).toHaveTextContent("A tárolt szöveg")
    expect(body).toHaveAttribute("contenteditable", "true")
  })

  it("says when the body cannot be read, keeps the other fields savable, and reads it with „Újra”", async () => {
    // ra-core reports a failed call of the data provider on the console.
    const reported = vi.spyOn(console, "error").mockImplementation(() => {})
    let fails = true
    const { saves, reads } = mount("/admin/posts/7", {
      body: (content) =>
        fails ? refusal(503, "server_busy")() : Response.json({ content }),
    })
    await userEvent.type(await titleInput(), "!")
    await userEvent.click(
      await screen.findByRole("tab", { name: tabs.content })
    )
    expect(
      await screen.findByText(hu.resources.posts.content.unreadable)
    ).toBeVisible()
    expect(reported).toHaveBeenCalled()
    expect(
      screen.queryByRole("textbox", { name: hu.resources.posts.fields.content })
    ).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    expect(saves[0]?.[1]).not.toHaveProperty("content")

    fails = false
    const before = bodyReads(reads)
    await click(hu.resources.posts.content.retry)
    expect(
      await screen.findByRole("textbox", {
        name: hu.resources.posts.fields.content,
      })
    ).toHaveTextContent("A tárolt szöveg")
    expect(bodyReads(reads)).toBeGreaterThan(before)
    expect(screen.queryByText(hu.resources.posts.content.unreadable)).toBeNull()
  })

  it("warns of a body that the server refused to serve, and asks before a new one replaces it", async () => {
    // ADR 0108 Q6; research: DECISIONS R69 (D325).
    const { saves } = mount("/admin/posts/7", {
      body: () => Response.json({ content: "", refusal: "content_too_large" }),
    })
    await openBody()
    expect(screen.getByText(hu.editor.refused.title)).toBeVisible()
    expect(
      screen.getByText(
        hu.editor.refused.body.replace(
          "%{reason}",
          hu.editor.refused.content_too_large
        )
      )
    ).toBeVisible()
    await makeHeading()
    await click(save_and_edit)
    expect(
      await screen.findByText(hu.editor.refused.confirm_required)
    ).toBeVisible()
    expect(saves).toEqual([])
    await userEvent.click(
      screen.getByRole("checkbox", { name: hu.editor.refused.confirm })
    )
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /posts/7", expect.objectContaining({ content: "<h2></h2>" })],
      ])
    })
  })

  it("is read only on a published post that a writer opens", async () => {
    mount("/admin/posts/7", { post: { ...DRAFT, published: true } })
    expect(await openBody()).toHaveAttribute("contenteditable", "false")
    expect(
      screen.getByRole("button", { name: hu.editor.toolbar.bold })
    ).toBeDisabled()
  })

  it("sends no body after a save of the other fields, when an edit of the body is taken back", async () => {
    // The save moves the version and keeps the body that the form read,
    // whose canonical form the editor still knows.
    const { saves, reads } = mount("/admin/posts/7", {
      post: () => ({
        ...DRAFT,
        version: `2026-12-20T10:00:00.00000${saves.length}Z`,
      }),
    })
    await userEvent.type(await titleInput(), "!")
    const body = await openBody()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    expect(saves[0]?.[1]).not.toHaveProperty("content")
    await screen.findByText(hu.ra.notification.updated.split(" |||| ")[0])
    expect(bodyReads(reads)).toBe(1)
    expect(body).toHaveAttribute("contenteditable", "true")
    // On and off again: the body is as stored.
    await makeHeading()
    await makeHeading()
    expect(body.querySelector("h2")).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).not.toHaveProperty("content")
  })

  it("keeps the editor read only while the body of a newer version is read", async () => {
    // Nothing is typed over a body that the editor has not shown yet.
    let post: PostResponse = DRAFT
    let release: (() => void) | undefined
    const { queryClient, reads } = mount("/admin/posts/7", {
      post: () => post,
      body: (content) =>
        bodyReads(reads) <= 1
          ? Response.json({ content })
          : new Promise((resolve) => {
              release = () =>
                resolve(Response.json({ content: "<p>Máshol írt szöveg</p>" }))
            }),
    })
    const body = await openBody()
    const bold = () =>
      screen.getByRole("button", { name: hu.editor.toolbar.bold })
    expect(body).toHaveAttribute("contenteditable", "true")
    // Another editor's save, which the form reads when the window gets the
    // focus again: a version that this page did not save.
    post = { ...DRAFT, version: "2026-11-30T08:00:00.000009Z" }
    await act(() => queryClient.refetchQueries({ stale: true }))
    await waitFor(() => {
      expect(release).toBeDefined()
    })
    expect(body).toHaveAttribute("contenteditable", "false")
    expect(bold()).toBeDisabled()
    act(() => {
      release?.()
    })
    await waitFor(() => {
      expect(body).toHaveAttribute("contenteditable", "true")
    })
    expect(bold()).toBeEnabled()
    expect(body).toHaveTextContent("Máshol írt szöveg")
  })

  it("reads the body again after a save over a newer version that sent none", async () => {
    // „Mentés így is” keeps the other save's body, which the form has not
    // read (ADR 0064).
    let post: PostResponse = DRAFT
    const { saves, reads } = mount("/admin/posts/7", {
      post: () => post,
      refuse: refusal(409, "record_changed"),
    })
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await userEvent.type(await titleInput(), "!")
    await openBody()
    post = { ...DRAFT, version: "2026-11-30T08:00:00.000009Z" }
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    // The answer of the save over it.
    post = { ...DRAFT, version: "2026-11-30T08:00:00.000010Z" }
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(bodyReads(reads)).toBe(2)
    })
    expect(saves[1]?.[1]).toMatchObject({ overwrite: true })
    expect(saves[1]?.[1]).not.toHaveProperty("content")
  })

  it("holds back the save of a version loaded while the body could not be read, and saves it once the body is read", async () => {
    // ra-core reports a failed call of the data provider on the console.
    vi.spyOn(console, "error").mockImplementation(() => {})
    let fails = true
    const { saves } = mount("/admin/posts/7", {
      body: (content) =>
        fails ? refusal(503, "server_busy")() : Response.json({ content }),
    })
    await userEvent.click(
      await screen.findByRole("tab", { name: tabs.content })
    )
    expect(
      await screen.findByText(hu.resources.posts.content.unreadable)
    ).toBeVisible()
    await click(hu.history.title)
    await click(LOAD_FIRST)
    await click(save_and_edit)
    // The version's copy is sent only once the editor has loaded it.
    expect(await screen.findByText(hu.editor.unread.blocked)).toBeVisible()
    expect(saves).toEqual([])

    fails = false
    await click(hu.resources.posts.content.retry)
    expect(
      await screen.findByRole("textbox", {
        name: hu.resources.posts.fields.content,
      })
    ).toHaveTextContent("Régi hír")
    await waitFor(() => {
      expect(screen.queryByText(hu.editor.unread.blocked)).toBeNull()
    })
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({
            content: BODY_COPY_STORED,
            revert_of: 1,
          }),
        ],
      ])
    })
  })

  it("shows the server's refusal of a body under the editor, keeps the body and focuses the editor", async () => {
    // ADR 0094: the envelope of the first finding, on `content`, and every
    // finding in `problems`. The editor counts no image without a text here,
    // so its own refusal let the save through: a tab of an older admin could.
    // ra-core reports the refused save on the console.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const src = "/storage/uploads/kep.jpg"
    const { saves } = mount("/admin/posts/7", {
      refuse: () =>
        Response.json(
          {
            error: "image_alt_missing",
            description: "English text",
            field: "content",
            params: { index: 1, src },
            problems: [
              { code: "image_alt_missing", index: 1, detail: { src } },
            ],
          },
          { status: 422 }
        ),
    })
    const body = await openBody()
    await makeHeading()
    // Away from the tab: the refused save opens it again.
    await userEvent.click(screen.getByRole("tab", { name: tabs.properties }))
    await click(save_and_edit)
    const message = hu.errors.image_alt_missing.replace("%{index}", "1")
    expect(await screen.findByText(message)).toBeVisible()
    expect(body).toHaveAccessibleDescription(`${help.content} ${message}`)
    await waitFor(() => {
      expect(body).toHaveFocus()
    })
    expect(body.querySelector("h2")).toHaveTextContent("A tárolt szöveg")
    // The stub refuses only the first save.
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).toEqual(
      expect.objectContaining({ content: "<h2>A tárolt szöveg</h2>" })
    )
  })

  it("asks the refused body's question again for each new reading of the body, which a save of the other fields is not", async () => {
    // Whether another editor has saved a newer version.
    let newer = false
    const { queryClient, saves, reads } = mount("/admin/posts/7", {
      post: () => ({
        ...DRAFT,
        version: newer
          ? "2026-12-20T11:00:00.000001Z"
          : `2026-12-20T10:00:00.00000${saves.length}Z`,
      }),
      body: () => Response.json({ content: "", refusal: "content_too_deep" }),
    })
    await userEvent.type(await titleInput(), "!")
    await openBody()
    const tick = () =>
      screen.getByRole("checkbox", { name: hu.editor.refused.confirm })
    await userEvent.click(tick())
    expect(tick()).toBeChecked()
    // A save of the other fields keeps the stored body, and the answer.
    await click(save_and_edit)
    await screen.findByText(hu.ra.notification.updated.split(" |||| ")[0])
    expect(bodyReads(reads)).toBe(1)
    expect(tick()).toBeChecked()
    // Another editor's version is read again: the same refusal, asked anew.
    newer = true
    await act(() => queryClient.refetchQueries({ stale: true }))
    await waitFor(() => {
      expect(bodyReads(reads)).toBe(2)
    })
    await waitFor(() => {
      expect(tick()).not.toBeChecked()
    })
  })

  it("warns of a version whose body came empty over the stored body, and asks before the save empties it", async () => {
    // A version whose body was empty comes as "" (editor.md §12.4).
    const revision: RevisionFieldsResponse = {
      ...REVISION_FIELDS,
      fields: REVISION_FIELDS.fields.map((field) =>
        field.name === "content" ? { ...field, value: "" } : field
      ),
    }
    const { saves } = mount("/admin/posts/7", { revision })
    await openBody()
    await click(hu.history.title)
    await click(LOAD_FIRST)
    expect(await screen.findByText(hu.editor.empty_copy.title)).toBeVisible()
    await click(save_and_edit)
    expect(
      await screen.findByText(hu.editor.empty_copy.confirm_required)
    ).toBeVisible()
    expect(saves).toEqual([])
    await userEvent.click(
      screen.getByRole("checkbox", { name: hu.editor.empty_copy.confirm })
    )
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({ content: "<p></p>", revert_of: 1 }),
        ],
      ])
    })
  })

  it("marks a version whose body the server refused, asks before its revert, loads it only when confirmed, and asks nothing more before the save", async () => {
    // The title is on the closed first tab, which stays mounted.
    const hiddenTitle = () =>
      screen.getByRole("textbox", { name: /^Cím/, hidden: true })
    // The revision answer names the reason beside the refused copy
    // (research: DECISIONS R70 (D327)).
    const revision: RevisionFieldsResponse = {
      ...REVISION_FIELDS,
      fields: REVISION_FIELDS.fields.map((field) =>
        field.name === "content"
          ? { ...field, value: "", refusal: "content_too_deep" }
          : field
      ),
    }
    // Three revisions, so that the one loaded is neither the first nor the
    // newest, and the question must name its own number.
    const { saves } = mount("/admin/posts/7", {
      revision,
      revisions: revisionList(3),
    })
    const surface = await openBody()
    await click(hu.history.title)
    // The comparison says so, in words, where it would say „üres”.
    const reason = hu.editor.refused.content_too_deep
    const versions = await screen.findByRole("region", {
      name: hu.resources.posts.fields.content,
    })
    const marked = hu.history.compare.refused.replace("%{reason}", reason)
    expect(within(versions).getAllByText(marked)).toHaveLength(2)
    expect(versions.querySelector("iframe")).toBeNull()

    const { title, body, confirm } = hu.history.revert.refused
    const loadSecond = "Visszaállítás erre a változatra: 2. változat"
    /** Opens the question about revision 2. */
    const ask = async () => {
      await click(loadSecond)
      return screen.findByRole("dialog", {
        name: title.replace("%{number}", "2"),
      })
    }
    /** Checks that the question closed and the form is as it was. */
    const nothingLoaded = async () => {
      await waitFor(() => {
        expect(screen.queryByRole("dialog")).toBeNull()
      })
      expect(hiddenTitle()).toHaveValue(DRAFT.title)
      expect(surface).toHaveTextContent("A tárolt szöveg")
      expect(
        screen.queryByText(hu.history.revert.loaded.replace("%{number}", "2"))
      ).toBeNull()
      expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    }

    // The revert asks first; Escape loads nothing, and neither does „Mégse”.
    let question = await ask()
    expect(
      within(question).getByText(body.replace("%{reasons}", reason))
    ).toBeVisible()
    await userEvent.keyboard("{Escape}")
    await nothingLoaded()
    question = await ask()
    await userEvent.click(
      within(question).getByRole("button", { name: hu.ra.action.cancel })
    )
    await nothingLoaded()

    // Confirmed, the version is loaded with its empty body. That answer was
    // the warning: the save asks no question of its own about the body.
    question = await ask()
    await userEvent.click(
      within(question).getByRole("button", { name: confirm })
    )
    await waitFor(() => {
      expect(hiddenTitle()).toHaveValue("2026-01-05")
    })
    expect(
      await screen.findByText(
        hu.history.revert.loaded.replace("%{number}", "2")
      )
    ).toBeVisible()
    await waitFor(() => {
      expect(surface.textContent).toBe("")
    })
    expect(screen.queryByText(hu.editor.empty_copy.title)).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({ content: "<p></p>", revert_of: 2 }),
        ],
      ])
    })
    expect(screen.queryByText(hu.editor.empty_copy.confirm_required)).toBeNull()
  })
})

describe("the switches of the „Közzététel” tab", () => {
  it("are disabled without „publish posts”, also on a new post", async () => {
    mount("/admin/posts/create")
    const { published, featured } = await openPublishing()
    expect(await screen.findByText(help.publish_posts_needed)).toBeVisible()
    for (const [input, text] of [
      [published, help.published],
      [featured, help.featured],
    ] as const) {
      expect(input).toBeVisible()
      expect(input).toHaveAttribute("aria-disabled", "true")
      expect(input).not.toBeChecked()
      expect(screen.getByText(text)).toBeVisible()
      await userEvent.click(input)
      expect(input).not.toBeChecked()
    }
  })

  it("publish and feature a post, and the save sends both", async () => {
    const { saves, queryClient } = mount("/admin/posts/7", { me: PUBLISHER })
    const { published, featured } = await openPublishing()
    await accessChecksAnswered(queryClient)
    expect(screen.queryByText(help.publish_posts_needed)).toBeNull()
    const author = within(screen.getByText(/^Szerző/))
    expect(author.queryByText("*", { exact: false })).toBeNull()
    await userEvent.click(published)
    // SHR-07: a published post needs an author.
    expect(author.getByText("*", { exact: false })).toBeInTheDocument()
    await userEvent.click(featured)
    expect(published).toBeChecked()
    expect(featured).toBeChecked()
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({ published: true, featured: true }),
        ],
      ])
    })
  })

  it("stay as they are when a revision is loaded, and the notice names those it had otherwise", async () => {
    // ADR 0063: a revert loads every field but these two. The revision is a
    // featured draft's; the post is published and is not featured.
    const { saves } = mount("/admin/posts/7", {
      me: PUBLISHER,
      post: { ...DRAFT, published: true, featured: false },
    })
    await click(hu.history.title)
    await click(LOAD_FIRST)
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("2026-01-05")
    })
    // In the order of the form, by the labels of the switches, in the plural.
    const kept = screen.getByText(keptNotice("Közzétéve", "Kiemelt"))
    expect(kept).toBeVisible()
    expect(kept).toHaveTextContent(/^Ezek a mezők a betöltött változatban /)
    expect(switches().published).toBeChecked()
    expect(switches().featured).not.toBeChecked()

    // A switch set as the revision has it leaves the notice.
    const { published, featured } = await openPublishing()
    await userEvent.click(featured)
    expect(await screen.findByText(keptNotice("Közzétéve"))).toBeVisible()
    await userEvent.click(screen.getByRole("tab", { name: tabs.properties }))

    // The undo takes back the loaded fields and leaves the switches alone.
    await click(hu.history.revert.undo)
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue(DRAFT.title)
    })
    expect(screen.queryByText(KEPT)).toBeNull()
    expect(published).toBeChecked()
    expect(featured).toBeChecked()

    // Loaded again, the switch that the editor set keeps that too.
    await click(LOAD_FIRST)
    expect(await screen.findByText(keptNotice("Közzétéve"))).toBeVisible()
    expect(await titleInput()).toHaveValue("2026-01-05")
    expect(published).toBeChecked()
    expect(featured).toBeChecked()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({
            title: "2026-01-05",
            color: "#FDD835",
            featured: true,
            published: true,
            revert_of: 1,
          }),
        ],
      ])
    })
  })

  it("follow the record that another editor changed while a revision is loaded", async () => {
    let post: PostResponse = DRAFT
    const { queryClient, saves } = mount("/admin/posts/7", {
      me: PUBLISHER,
      post: () => post,
    })
    await click(hu.history.title)
    await click(LOAD_FIRST)
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("2026-01-05")
    })
    // Featured in the revision, not in the record.
    expect(screen.getByText(keptNotice("Kiemelt"))).toBeVisible()

    // What react-query does when the window gets the focus again: the
    // switches follow the stored post, the loaded fields stay.
    post = { ...DRAFT, published: true, featured: true }
    await act(() =>
      queryClient.refetchQueries({ queryKey: ["posts", "getOne"] })
    )
    expect(await screen.findByText(keptNotice("Közzétéve"))).toBeVisible()
    expect(switches().published).toBeChecked()
    expect(switches().featured).toBeChecked()
    expect(await titleInput()).toHaveValue("2026-01-05")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({
            title: "2026-01-05",
            featured: true,
            published: true,
            revert_of: 1,
          }),
        ],
      ])
    })
  })

  it("are not named when the revision had them as the form does", async () => {
    mount("/admin/posts/7", { post: { ...DRAFT, featured: true } })
    await click(hu.history.title)
    await click(LOAD_FIRST)
    expect(await screen.findByText(/^Betöltve az űrlapba: 1\./)).toBeVisible()
    expect(await titleInput()).toHaveValue("2026-01-05")
    expect(screen.queryByText(KEPT)).toBeNull()
  })

  it("keep a published post published, so a version without an author is refused at the author", async () => {
    // ADR 0063, "Consequences": the version is a draft's that had no author,
    // which a published post may not lack. The server refuses the save at the
    // author's input until the editor picks one or unpublishes the post.
    const { saves } = mount("/admin/posts/7", {
      me: PUBLISHER,
      post: { ...DRAFT, published: true },
      revision: {
        ...REVISION_FIELDS,
        fields: REVISION_FIELDS.fields.map((field) =>
          field.name === "author_id" ? { ...field, value: null } : field
        ),
      },
      refuse: refusal(422, "post.author_required", "author_id"),
    })
    await click(hu.history.title)
    await click(LOAD_FIRST)
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("2026-01-05")
    })
    expect(screen.getByText(keptNotice("Közzétéve", "Kiemelt"))).toBeVisible()
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(authorButton()).toHaveAccessibleDescription(
        `${help.author} ${hu.errors["post.author_required"]}`
      )
    })
    expect(authorButton()).toBeVisible()
    expect(saves).toEqual([
      [
        "PUT /posts/7",
        expect.objectContaining({
          title: "2026-01-05",
          author_id: null,
          featured: false,
          published: true,
          revert_of: 1,
        }),
      ],
    ])
    // The form keeps the loaded version and the switch for the next try.
    expect(await titleInput()).toHaveValue("2026-01-05")
    expect(switches().published).toBeChecked()
    expect(screen.getByText(/^Betöltve az űrlapba: 1\./)).toBeVisible()
  })
})

describe("a published post", () => {
  it("is edited with „publish posts”", async () => {
    const { queryClient, saves } = mount("/admin/posts/7", {
      me: PUBLISHER,
      post: { ...DRAFT, published: true },
    })
    expect(await titleInput()).toBeEnabled()
    await accessChecksAnswered(queryClient)
    expect(screen.queryByText(hu.errors["post.published_locked"])).toBeNull()
    expect(
      screen.getByRole("button", { name: hu.ra.action.delete })
    ).toBeInTheDocument()
    await userEvent.type(await titleInput(), "!")
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({
            title: `${DRAFT.title}!`,
            published: true,
          }),
        ],
      ])
    })
  })

  it("locks a writer's open form when another editor publishes it, and opens it again", async () => {
    let post: PostResponse = DRAFT
    const { queryClient } = mount("/admin/posts/7", { post: () => post })
    expect(await titleInput()).toBeEnabled()
    await accessChecksAnswered(queryClient)
    expect(
      screen.getByRole("button", { name: save_and_back })
    ).toBeInTheDocument()

    post = { ...DRAFT, published: true }
    // What react-query does when the window gets the focus again, for the
    // post alone: the access question is the form's to ask again.
    const readAgain = () =>
      act(() => queryClient.refetchQueries({ queryKey: ["posts", "getOne"] }))
    await readAgain()
    expect(
      await screen.findByText(hu.errors["post.published_locked"])
    ).toBeVisible()
    expect(await titleInput()).toBeDisabled()
    expect(screen.queryByRole("button", { name: save_and_back })).toBeNull()

    post = DRAFT
    await readAgain()
    await waitFor(async () => {
      expect(await titleInput()).toBeEnabled()
    })
    expect(
      screen.getByRole("button", { name: save_and_back })
    ).toBeInTheDocument()
  })

  it("is read only at its form's address without it, with its history", async () => {
    const { queryClient } = mount("/admin/posts/7", {
      post: { ...DRAFT, published: true },
    })
    expect(
      await screen.findByText(hu.errors["post.published_locked"])
    ).toBeVisible()
    for (const input of [
      await titleInput(),
      descriptionInput(),
      dateInput(),
      labelsButton(),
      authorButton(),
      screen.getByRole("button", { name: "„Alma szakkör” levétele" }),
      colorInput(),
      imageButton(replace),
    ]) {
      expect(input).toBeDisabled()
    }
    for (const input of Object.values(switches())) {
      expect(input).toHaveAttribute("aria-disabled", "true")
    }
    expect(switches().published).toBeChecked()
    await accessChecksAnswered(queryClient)
    // The writer lock covers its move to the trash too (ADR 0018 §1.2).
    for (const name of [
      save_and_back,
      save_and_edit,
      save_and_new,
      hu.ra.action.delete,
    ]) {
      expect(screen.queryByRole("button", { name })).toBeNull()
    }
    await click(hu.history.title)
    expect(await screen.findAllByText("2. változat")).not.toHaveLength(0)
    expect(
      screen.queryByRole("button", { name: /^Visszaállítás erre/ })
    ).toBeNull()
  })
})

describe("a refused post", () => {
  it.each([
    [
      "post.date_required",
      "date",
      {},
      dateInput,
      `${help.date} A dátum megadása kötelező.`,
    ],
    [
      "field_invalid_day",
      "date",
      { max_year: 2099 },
      dateInput,
      `${help.date} Ezt a napot nem lehet menteni. Adj meg egy 1984 és 2099 közötti napot!`,
    ],
    [
      "field_too_long",
      "title",
      { max: 255 },
      titleInput,
      "Legfeljebb 255 karakter lehet.",
    ],
    [
      "field_unavailable_record",
      "label_ids",
      {},
      labelsButton,
      `${help.labels} ${hu.errors.field_unavailable_record}`,
    ],
    [
      "field_unavailable_record",
      "author_id",
      {},
      authorButton,
      `${help.author} ${hu.errors.field_unavailable_record}`,
    ],
    [
      "post.author_required",
      "author_id",
      {},
      authorButton,
      `${help.author} Közzétételhez szerző megadása szükséges.`,
    ],
    [
      "post.index_image_required",
      "index_image",
      {},
      () => imageButton(replace),
      `${help.index_image} Az indexkép megadása kötelező.`,
    ],
  ])("shows %s at its input", async (code, field, params, input, message) => {
    const { router, saves } = mount("/admin/posts/7", {
      refuse: refusal(422, code, field, params),
    })
    await titleInput()
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await input()).toHaveAccessibleDescription(message)
    })
    expect(router.state.location.pathname).toBe("/admin/posts/7")
    expect(saves).toHaveLength(1)
  })

  it.each([
    ["label_ids", "Címkék", labelsButton, "sport"],
    ["author_id", "Szerző", authorButton, "Őz szakkör"],
  ])(
    "tells of a refused %s that was changed during the save by the name of its picker, „%s”",
    async (field, name, button, other) => {
      let answer = () => {}
      const { saves } = mount("/admin/posts/7", {
        hold: new Promise((resolve) => {
          answer = resolve
        }),
        refuse: refusal(422, "field_unavailable_record", field),
      })
      await titleInput()
      const description = button().getAttribute("aria-describedby")
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await click(save_and_edit)
      await waitFor(() => {
        expect(saves).toHaveLength(1)
      })
      await pick(button(), other)
      answer()
      expect(
        await screen.findByText(
          `A mentés nem sikerült. ${name}: ${hu.errors.field_unavailable_record} Ha közben már javítottad, mentsd el újra!`
        )
      ).toBeInTheDocument()
      expect(button()).not.toHaveAttribute("aria-invalid", "true")
      expect(button().getAttribute("aria-describedby")).toBe(description)
    }
  )

  it("tells in a notice of the missing author of a post that is no longer to be published", async () => {
    let answer = () => {}
    const { saves } = mount("/admin/posts/7", {
      me: PUBLISHER,
      post: { ...DRAFT, author_id: null, author_name: null },
      hold: new Promise((resolve) => {
        answer = resolve
      }),
      refuse: refusal(422, "post.author_required", "author_id"),
    })
    const { published } = await openPublishing()
    await waitFor(() => {
      expect(published).not.toHaveAttribute("aria-disabled", "true")
    })
    await userEvent.click(published)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    await userEvent.click(switches().published)
    answer()
    expect(
      await screen.findByText(
        `A mentés nem sikerült. Szerző: ${hu.errors["post.author_required"]} Ha közben már javítottad, mentsd el újra!`
      )
    ).toBeInTheDocument()
    // A draft needs no author, so nothing is refused at its picker, and the
    // picker's tab stays closed.
    expect(document.querySelector('[aria-invalid="true"]')).toBeNull()
    expect(switches().published).toBeVisible()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]?.[1]).toMatchObject({ published: false, author_id: null })
  })

  it("opens the author's tab when a post to publish has none", async () => {
    mount("/admin/posts/7", {
      me: PUBLISHER,
      refuse: refusal(422, "post.author_required", "author_id"),
    })
    const { published } = await openPublishing()
    await waitFor(() => {
      expect(published).not.toHaveAttribute("aria-disabled", "true")
    })
    await userEvent.click(published)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(() => {
      expect(authorButton()).toHaveAccessibleDescription(
        `${help.author} ${hu.errors["post.author_required"]}`
      )
    })
    expect(authorButton()).toBeVisible()
    expect(switches().published).toBeChecked()
  })

  it.each([
    // Published meanwhile, or the permission taken away.
    [403, "post.published_locked", null],
    [403, "post.featured_requires_publish", null],
  ] as const)("shows %i %s as a notification", async (status, code, field) => {
    mount("/admin/posts/7", { refuse: refusal(status, code, field) })
    await titleInput()
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    expect(await screen.findByText(hu.errors[code])).toBeInTheDocument()
    expect(await titleInput()).toHaveValue(DRAFT.title)
  })

  it("is read again when another editor featured it, so the next save passes", async () => {
    let post: PostResponse = DRAFT
    const { saves } = mount("/admin/posts/7", {
      post: () => post,
      refuse: refusal(403, "post.featured_requires_publish", null),
    })
    await userEvent.type(await titleInput(), "!")
    post = { ...DRAFT, featured: !DRAFT.featured }
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(switches().featured.getAttribute("aria-checked")).toBe(
        String(post.featured)
      )
    })
    // What was typed is still there, and goes out with the stored switch.
    expect(await titleInput()).toHaveValue(`${DRAFT.title}!`)
    await click(save_and_edit)
    const title = `${DRAFT.title}!`
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /posts/7",
          expect.objectContaining({ title, featured: DRAFT.featured }),
        ],
        [
          "PUT /posts/7",
          expect.objectContaining({ title, featured: post.featured }),
        ],
      ])
    })
  })

  it("becomes read only when another editor published it, with what was typed", async () => {
    let post: PostResponse = DRAFT
    mount("/admin/posts/7", {
      post: () => post,
      refuse: refusal(403, "post.published_locked", null),
    })
    await userEvent.type(await titleInput(), "!")
    post = { ...DRAFT, published: true }
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await titleInput()).toBeDisabled()
    })
    expect(await titleInput()).toHaveValue(`${DRAFT.title}!`)
    expect(screen.queryByRole("button", { name: save_and_back })).toBeNull()
  })

  it("is not read again after another refusal", async () => {
    const { reads } = mount("/admin/posts/7", {
      refuse: refusal(422, "post.index_image_required", "index_image"),
    })
    await titleInput()
    const readings = () => reads.filter((path) => path === "/posts/7").length
    await waitFor(() => {
      expect(readings()).toBe(1)
    })
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await screen.findByText(hu.errors["post.index_image_required"])
    expect(readings()).toBe(1)
  })
})

describe("a post saved elsewhere meanwhile (ADR 0064)", () => {
  it("refuses the save, keeps the typed title, and saves over the newer version on purpose", async () => {
    let post: PostResponse = DRAFT
    const { router, saves } = mount("/admin/posts/7", {
      post: () => post,
      refuse: refusal(409, "record_changed"),
    })
    await userEvent.type(await titleInput(), "!")
    // Another editor's save, which the form has not read.
    post = {
      ...DRAFT,
      title: "Máshol írt hír",
      version: "2026-11-30T08:00:00.000009Z",
    }
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveFocus()
    expect(await titleInput()).toHaveValue(`${DRAFT.title}!`)
    expect(router.state.location.pathname).toBe("/admin/posts/7")

    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    // As „Mentés és vissza” would have: back to the list.
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts")
    })
    expect(saves.map(([request]) => request)).toEqual([
      "PUT /posts/7",
      "PUT /posts/7",
    ])
    const [refused, overwritten] = saves.map(([, body]) => body)
    expect(refused).toMatchObject({
      title: `${DRAFT.title}!`,
      version: DRAFT.version,
    })
    expect(refused).not.toHaveProperty("overwrite")
    expect(overwritten).toEqual({
      ...(refused as object),
      overwrite: true,
    })
  })
})
