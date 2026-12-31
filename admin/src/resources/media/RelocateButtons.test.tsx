/**
 * „Átnevezés” and „Áthelyezés” of the „Médiatár” screen (parity FILE-01,
 * ADR 0015 §5) mounted as `main.tsx` mounts the admin, over one `fetch` stub
 * that plays `/api/admin/auth/me` and the media library's folders, rename,
 * move and references. Every file, post, page and account is invented.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { AccessAction } from "@/bindings/AccessAction"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaReferenceResponse } from "@/bindings/MediaReferenceResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { overtakenRead } from "@/test/overtaken-read"

import { answeredReferences } from "./MediaReferences"

/** The folder at `id`. */
function folder(id: string): MediaEntryResponse {
  return {
    id,
    name: id.slice(id.lastIndexOf("/") + 1),
    kind: "folder",
    size: null,
    modified_at: "2026-10-24T12:05:00Z",
    src: null,
    public_url: null,
  }
}

/** An invented PDF at `id`. */
function pdf(id: string): MediaEntryResponse {
  return {
    ...folder(id),
    kind: "pdf",
    size: 1536,
    src: `/storage/${id}`,
    public_url: `https://verseghy-gimnazium.net/storage/${id}`,
  }
}

/** The same entry at another path. */
function moved(entry: MediaEntryResponse, id: string): MediaEntryResponse {
  return entry.kind === "folder" ? folder(id) : pdf(id)
}

/** A JSON answer. */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status })
}

/** A refusal's envelope. */
function refusal(error: string, field: string | null, params: object = {}) {
  return { error, description: "d", field, params }
}

/** What every place below holds unless it says otherwise. */
const PLACE = { date: null, place: null, trashed: false, blocks: false }

/** Three places that link an entry, one of them in the trash. */
const PLACES: MediaReferenceResponse[] = [
  { ...PLACE, resource: "posts", id: 7, title: "Meghívó a szalagavatóra" },
  { ...PLACE, resource: "pages", id: 2, title: "Felvételi", trashed: true },
  { ...PLACE, resource: "menu_items", id: 5, title: "Dokumentumok" },
]

/**
 * A notice with a long message, the links of a live and of a trashed banner,
 * and an event, which link an entry too.
 */
const MORE_PLACES: MediaReferenceResponse[] = [
  {
    ...PLACE,
    resource: "notices",
    id: 3,
    title: "A beiratkozáshoz szükséges nyomtatvány letölthető a honlapról.",
  },
  { ...PLACE, resource: "banners", id: 50, title: "Példa Kft.", place: 2 },
  {
    ...PLACE,
    resource: "banners",
    id: 51,
    title: "Minta Bt.",
    trashed: true,
  },
  { ...PLACE, resource: "events", id: 9, title: "Nyílt nap", trashed: true },
]

/** The records that keep an entry where it is, and a post that links it. */
const KEEPERS: MediaReferenceResponse[] = [
  {
    ...PLACE,
    resource: "diaktoll_issues",
    id: 40,
    title: "Téli szám",
    date: "2026-12-14",
    blocks: true,
  },
  {
    ...PLACE,
    resource: "banners",
    id: 50,
    title: "Példa Kft.",
    place: 2,
    blocks: true,
  },
  {
    ...PLACE,
    resource: "banners",
    id: 51,
    title: "Minta Bt.",
    trashed: true,
    blocks: true,
  },
  PLACES[0],
]

/** What the stub answers to a request of the references. */
type ReferencesAnswer = Response | Promise<Response>

/**
 * Mounts the admin at `entry` for an account with `actions` on the library.
 *
 * @param entry - the address.
 * @param actions - the account's actions on `media`.
 * @param references - the answer to each read of the references.
 * @param refused - the `409` that every rename and move gets, if any.
 * @returns the server's folders by path, the paths that were listed, and
 *   the bodies of the renames and moves that were sent.
 */
function mountAdmin(
  entry: string,
  actions: AccessAction[] = ["list", "create", "edit"],
  references: (path: string) => ReferencesAnswer = () =>
    json(200, { data: [], total: 0 }),
  refused?: object
) {
  const me: MeResponse = {
    pid: "5d0e6a3c-1f2b-4c3d-8e4f-5a6b7c8d9e0f",
    name: "Próba Szerkesztő",
    email: "proba@example.test",
    scope: "admin",
    roles: [],
    permissions: ["manage media"],
    is_admin: false,
    totp_enabled: false,
    version: "2026-12-09T08:00:00.000001Z",
    access: { media: actions },
  }
  const folders = new Map<string, MediaEntryResponse[]>([
    ["uploads", [folder("uploads/docs"), folder("uploads/posts")]],
    [
      "uploads/docs",
      [folder("uploads/docs/belső"), pdf("uploads/docs/terv.pdf")],
    ],
    ["uploads/docs/belső", []],
    ["uploads/posts", [pdf("uploads/posts/Meghivo.pdf")]],
  ])
  const listed: string[] = []
  const sent: { route: string; body: unknown }[] = []

  /** Moves the entry at `from` to `to`, with every folder below it. */
  function relocate(from: string, to: string): MediaEntryResponse | undefined {
    const parent = from.slice(0, from.lastIndexOf("/"))
    const target = to.slice(0, to.lastIndexOf("/"))
    const siblings = folders.get(parent) ?? []
    const found = siblings.find(({ id }) => id === from)
    if (found === undefined) {
      return undefined
    }
    const answer = moved(found, to)
    folders.set(
      parent,
      siblings.filter(({ id }) => id !== from)
    )
    folders.set(target, [...(folders.get(target) ?? []), answer])
    for (const [path, entries] of [...folders]) {
      if (path === from || path.startsWith(`${from}/`)) {
        folders.delete(path)
        const renamed = `${to}${path.slice(from.length)}`
        folders.set(
          renamed,
          entries.map((each) =>
            moved(each, `${to}${each.id.slice(from.length)}`)
          )
        )
      }
    }
    return answer
  }

  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    if (url.pathname === "/api/admin/auth/me") {
      return json(200, me)
    }
    if (url.pathname === "/api/admin/media/references") {
      return references(url.searchParams.get("path") ?? "")
    }
    if (
      url.pathname === "/api/admin/media/rename" ||
      url.pathname === "/api/admin/media/move"
    ) {
      const body = JSON.parse(String(init?.body)) as {
        path: string
        name?: string
        folder?: string
      }
      sent.push({ route: url.pathname, body })
      if (refused !== undefined) {
        return json(409, refused)
      }
      const { path } = body
      const to =
        body.name === undefined
          ? `${body.folder}/${path.slice(path.lastIndexOf("/") + 1)}`
          : `${path.slice(0, path.lastIndexOf("/"))}/${body.name}`
      if (body.name?.endsWith(".html") === true) {
        return json(422, refusal("media.extension_changed", "name"))
      }
      const taken = (folders.get(to.slice(0, to.lastIndexOf("/"))) ?? []).some(
        ({ id }) => id === to
      )
      if (taken) {
        const name = to.slice(to.lastIndexOf("/") + 1)
        return json(
          409,
          refusal(
            "media.name_taken",
            body.name === undefined ? "folder" : "name",
            {
              name,
            }
          )
        )
      }
      const answer = relocate(path, to)
      return answer === undefined
        ? json(404, refusal("not_found", null))
        : json(200, answer)
    }
    const path = url.searchParams.get("path") ?? ""
    listed.push(path)
    const data = folders.get(path)
    return data === undefined
      ? json(404, refusal("not_found", null))
      : json(200, { data, total: data.length })
  })
  const sessionExpiry = createSessionExpiry()
  const options = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const queryClient = createAdminQueryClient()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...options,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(options)}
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
  return { folders, listed, sent, queryClient }
}

/** Opens the dialog of the row button called `name`. */
async function openDialog(name: string) {
  await userEvent.click(await screen.findByRole("button", { name }))
  return screen.findByRole("dialog")
}

beforeEach(() => {
  localStorage.clear()
  // sonner keeps its notifications outside React and shows those of the last
  // test again, where a test would find them in place of its own.
  toast.dismiss()
})

/**
 * The lines of a list.
 *
 * @param list - the list, or an element with one.
 * @returns the text of each line, in their order.
 */
function itemsOf(list: HTMLElement): (string | null)[] {
  return within(list)
    .getAllByRole("listitem")
    .map((item) => item.textContent)
}

describe("answeredReferences", () => {
  it("reads the places, and the empty answer of a sign-out as none", () => {
    expect(answeredReferences(PLACES)).toEqual(PLACES)
    expect(answeredReferences([])).toEqual([])
    expect(answeredReferences({})).toBeNull()
  })
})

describe("„Átnevezés”", () => {
  it("renames a file that nothing names, and shows it under its new name", async () => {
    const { sent } = mountAdmin("/admin/media?path=uploads/posts")
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    expect(dialog).toHaveTextContent(
      "Ezt nevezed át: uploads/posts/Meghivo.pdf"
    )
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    expect(input).toHaveValue("Meghivo.pdf")
    expect(input).toBeRequired()
    expect(input).toHaveAccessibleDescription(
      "A kiterjesztés nem változhat: az új név is „.pdf” végű legyen."
    )
    expect(
      await within(dialog).findByText(hu.media.references.none_file)
    ).toBeInTheDocument()
    const submit = within(dialog).getByRole("button", { name: "Átnevezés" })
    // The same name would change nothing.
    expect(submit).toBeDisabled()

    await userEvent.clear(input)
    await userEvent.type(input, "Meghívó 2026.pdf{Enter}")
    expect(await screen.findByText(hu.media.rename.done)).toBeInTheDocument()
    expect(screen.queryByRole("dialog")).toBeNull()
    expect(sent).toEqual([
      {
        route: "/api/admin/media/rename",
        body: { path: "uploads/posts/Meghivo.pdf", name: "Meghívó 2026.pdf" },
      },
    ])
    const table = await screen.findByRole("table")
    expect(
      await within(table).findByRole("row", { name: /Meghívó 2026\.pdf/ })
    ).toBeInTheDocument()
    expect(
      within(table).queryByRole("row", { name: /Meghivo\.pdf/ })
    ).toBeNull()
  })

  it("reads a folder that is on its way again", async () => {
    const { queryClient } = mountAdmin("/admin/media?path=uploads/posts")
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    await within(dialog).findByText(hu.media.references.none_file)
    const folder = overtakenRead(queryClient, [
      "media",
      "getList",
      { filter: { path: "uploads/docs" } },
    ])
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await userEvent.clear(input)
    await userEvent.type(input, "Meghívó 2026.pdf{Enter}")
    expect(await screen.findByText(hu.media.rename.done)).toBeInTheDocument()
    await folder.expectNewAnswer()
  })

  it("names the places that link the file, says no link is rewritten, and asks to confirm", async () => {
    const { sent } = mountAdmin(
      "/admin/media?path=uploads/posts",
      undefined,
      (path) =>
        path === "uploads/posts/Meghivo.pdf"
          ? json(200, { data: PLACES, total: 3 })
          : json(404, refusal("not_found", null))
    )
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    const warning = within(dialog).getByRole("status")
    expect(
      await within(warning).findByText("Ez a fájl 3 helyen szerepel.")
    ).toBeInTheDocument()
    expect(itemsOf(warning)).toEqual([
      "Bejegyzés: Meghívó a szalagavatóra",
      "Oldal: Felvételi (a lomtárban)",
      "Menüpont: Dokumentumok",
    ])
    expect(warning).toHaveTextContent(hu.media.references.not_rewritten)

    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await userEvent.clear(input)
    await userEvent.type(input, "Meghivo-2026.pdf")
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Átnevezés így is" })
    )
    expect(await screen.findByText(hu.media.rename.done)).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("names notices, banner links and events, and renames all the same", async () => {
    const { sent } = mountAdmin(
      "/admin/media?path=uploads/posts",
      undefined,
      () => json(200, { data: MORE_PLACES, total: 4 })
    )
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    const warning = within(dialog).getByRole("status")
    expect(
      await within(warning).findByText("Ez a fájl 4 helyen szerepel.")
    ).toBeInTheDocument()
    // The message is cut as in the notices' list.
    expect(itemsOf(warning)).toEqual([
      "Értesítés: A beiratkozáshoz szükséges nyomtatvány l…",
      "Partnerbanner linkje: 2. „Példa Kft.”",
      "Partnerbanner linkje: „Minta Bt.” (a lomtárban)",
      "Esemény: Nyílt nap (a lomtárban)",
    ])
    expect(warning).toHaveTextContent(hu.media.references.not_rewritten)
    expect(warning).not.toHaveTextContent(hu.media.references.blocked_hint)

    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await userEvent.clear(input)
    await userEvent.type(input, "Meghivo-2026.pdf")
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Átnevezés így is" })
    )
    expect(await screen.findByText(hu.media.rename.done)).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("names the issues and banners that keep the file, apart from what only links to it, and offers no rename", async () => {
    // The first banner keeps the file by its image, and links to it too.
    const { sent } = mountAdmin(
      "/admin/media?path=uploads/posts",
      undefined,
      () => json(200, { data: [...KEEPERS, MORE_PLACES[1]], total: 5 })
    )
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    const warning = within(dialog).getByRole("status")
    expect(
      await within(warning).findByText(hu.media.references.blocked_file)
    ).toBeInTheDocument()
    expect(
      within(warning).getByText(hu.media.references.linked_file)
    ).toBeInTheDocument()
    const [keeping, linking] = within(warning).getAllByRole("list")
    expect(itemsOf(keeping)).toEqual([
      "Diáktoll-szám: 2026. 12. 14. „Téli szám”",
      "Partnerbanner: 2. „Példa Kft.”",
      "Partnerbanner: „Minta Bt.” (a lomtárban)",
    ])
    expect(itemsOf(linking)).toEqual([
      "Bejegyzés: Meghívó a szalagavatóra",
      "Partnerbanner linkje: 2. „Példa Kft.”",
    ])
    // Nothing is left behind without a rename.
    expect(warning).toHaveTextContent(hu.media.references.blocked_hint)
    expect(warning).not.toHaveTextContent(hu.media.references.not_rewritten)
    // Enter sends nothing either.
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await userEvent.type(input, "x{Enter}")
    expect(
      within(dialog).getByRole("button", { name: "Átnevezés" })
    ).toBeDisabled()
    expect(sent).toEqual([])
  })

  it("shows the server's refusal of a file that a banner took meanwhile", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {})
    const { sent } = mountAdmin(
      "/admin/media?path=uploads/posts",
      undefined,
      undefined,
      refusal("media.named_by_banners", null, {
        count: 1,
        ids: "50",
        records: "2. „Példa Kft.”",
      })
    )
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    await within(dialog).findByText(hu.media.references.none_file)
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await userEvent.type(input, "x{Enter}")
    expect(
      await screen.findByText(
        /1 partnerbanner használja, .* Partnerbannerek: 2\. „Példa Kft\.”/
      )
    ).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("waits for the places before it renames", async () => {
    let answer: (response: Response) => void = () => {}
    mountAdmin(
      "/admin/media?path=uploads/posts",
      undefined,
      () =>
        new Promise<Response>((resolve) => {
          answer = resolve
        })
    )
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await userEvent.type(input, "x")
    expect(within(dialog).getByRole("status")).toHaveTextContent(
      hu.media.references.loading
    )
    expect(
      within(dialog).getByRole("button", { name: "Átnevezés" })
    ).toBeDisabled()
    answer(json(200, { data: PLACES.slice(0, 1), total: 1 }))
    expect(
      await within(dialog).findByRole("button", { name: "Átnevezés így is" })
    ).toBeEnabled()
    expect(dialog).toHaveTextContent("Ez a fájl 1 helyen szerepel.")
  })

  it("says so when the places cannot be read, and still renames", async () => {
    // ra-core logs the refused request.
    vi.spyOn(console, "error").mockImplementation(() => {})
    const { sent } = mountAdmin(
      "/admin/media?path=uploads/posts",
      undefined,
      () => json(503, refusal("server_busy", null))
    )
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    expect(
      await within(dialog).findByText(hu.media.references.failed)
    ).toBeInTheDocument()
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await userEvent.type(input, "x{Enter}")
    expect(await screen.findByText(hu.media.rename.done)).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("keeps the typed name and shows the refusal", async () => {
    const logged = vi.spyOn(console, "error").mockImplementation(() => {})
    const { sent } = mountAdmin("/admin/media?path=uploads/posts")
    const dialog = await openDialog("Átnevezés: Meghivo.pdf")
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    await within(dialog).findByText(hu.media.references.none_file)
    await userEvent.clear(input)
    await userEvent.type(input, "Meghivo.html{Enter}")
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      hu.errors["media.extension_changed"]
    )
    expect(input).toHaveValue("Meghivo.html")
    expect(input).toHaveAttribute("aria-invalid", "true")
    expect(input).toHaveAccessibleDescription(/kis- és nagybetű mindegy/)
    expect(logged.mock.calls.map(([error]) => String(error))).toEqual([
      "HttpError: errors.media.extension_changed",
    ])
    expect(sent).toHaveLength(1)
  })

  it("names no extension for a folder, and renames it with what is in it", async () => {
    const { listed } = mountAdmin("/admin/media")
    // The tree reads the folder's subfolders when it is opened.
    const tree = within(
      await screen.findByRole("navigation", { name: "Mappák" })
    )
    await userEvent.click(await tree.findByRole("button", { name: /„docs”/ }))
    expect(await tree.findByRole("link", { name: "belső" })).toBeInTheDocument()

    const dialog = await openDialog("Átnevezés: docs")
    const input = within(dialog).getByRole("textbox", { name: "Az új név" })
    expect(input).not.toHaveAccessibleDescription()
    expect(
      await within(dialog).findByText(hu.media.references.none_folder)
    ).toBeInTheDocument()
    await userEvent.clear(input)
    await userEvent.type(input, "iratok{Enter}")
    expect(await screen.findByText(hu.media.rename.done)).toBeInTheDocument()
    const table = await screen.findByRole("table")
    expect(
      await within(table).findByRole("link", { name: "iratok" })
    ).toBeInTheDocument()
    // The old folder's path is gone, so it is never read again.
    expect(listed.filter((path) => path === "uploads/docs")).toHaveLength(1)
  })

  it("is offered only with the edit action", async () => {
    mountAdmin("/admin/media?path=uploads/posts", ["list", "create"])
    await screen.findByRole("button", { name: "URL másolása: Meghivo.pdf" })
    expect(screen.queryByRole("button", { name: /^Átnevezés/ })).toBeNull()
    expect(screen.queryByRole("button", { name: /^Áthelyezés/ })).toBeNull()
  })
})

describe("„Áthelyezés”", () => {
  it("browses from the entry's folder and moves a file into another one", async () => {
    const { sent } = mountAdmin("/admin/media?path=uploads/posts")
    const dialog = await openDialog("Áthelyezés: Meghivo.pdf")
    expect(dialog).toHaveTextContent(
      "Ezt helyezed át: uploads/posts/Meghivo.pdf"
    )
    expect(dialog).toHaveTextContent("Ide kerül: uploads/posts")
    expect(dialog).toHaveTextContent(hu.media.move.same_folder)
    expect(
      await within(dialog).findByText(hu.media.references.none_file)
    ).toBeInTheDocument()
    expect(
      within(dialog).getByRole("button", { name: "Áthelyezés ide" })
    ).toBeDisabled()

    await userEvent.click(
      within(dialog).getByRole("button", { name: "Vissza a szülőmappába" })
    )
    await userEvent.click(
      await within(dialog).findByRole("button", { name: "docs" })
    )
    expect(dialog).toHaveTextContent("Ide kerül: uploads/docs")
    expect(dialog).not.toHaveTextContent(hu.media.move.same_folder)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Áthelyezés ide" })
    )
    expect(await screen.findByText(hu.media.move.done)).toBeInTheDocument()
    expect(sent).toEqual([
      {
        route: "/api/admin/media/move",
        body: { path: "uploads/posts/Meghivo.pdf", folder: "uploads/docs" },
      },
    ])
    await waitFor(() => {
      expect(screen.queryByRole("row", { name: /Meghivo\.pdf/ })).toBeNull()
    })
  })

  it("waits for the places before it moves, also once another folder is open", async () => {
    let answer: (response: Response) => void = () => {}
    const { sent } = mountAdmin(
      "/admin/media?path=uploads/posts",
      undefined,
      () =>
        new Promise<Response>((resolve) => {
          answer = resolve
        })
    )
    const dialog = await openDialog("Áthelyezés: Meghivo.pdf")
    expect(within(dialog).getByRole("status")).toHaveTextContent(
      hu.media.references.loading
    )
    // Another folder, so the entry's own folder no longer holds the button.
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Vissza a szülőmappába" })
    )
    await userEvent.click(
      await within(dialog).findByRole("button", { name: "docs" })
    )
    expect(dialog).toHaveTextContent("Ide kerül: uploads/docs")
    expect(dialog).not.toHaveTextContent(hu.media.move.same_folder)
    expect(
      within(dialog).getByRole("button", { name: "Áthelyezés ide" })
    ).toBeDisabled()
    expect(sent).toEqual([])

    answer(json(200, { data: PLACES.slice(0, 1), total: 1 }))
    expect(
      await within(dialog).findByRole("button", {
        name: "Áthelyezés ide így is",
      })
    ).toBeEnabled()
    expect(dialog).toHaveTextContent("Ez a fájl 1 helyen szerepel.")
  })

  it("never opens the moved folder, and warns of the places of its files", async () => {
    mountAdmin("/admin/media", undefined, () =>
      json(200, { data: PLACES, total: 3 })
    )
    const dialog = await openDialog("Áthelyezés: docs")
    expect(
      await within(dialog).findByText("A mappa fájljai 3 helyen szerepelnek.")
    ).toBeInTheDocument()
    expect(
      await within(dialog).findByRole("button", { name: "docs" })
    ).toBeDisabled()
    await userEvent.click(within(dialog).getByRole("button", { name: "posts" }))
    expect(dialog).toHaveTextContent("Ide kerül: uploads/posts")
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Áthelyezés ide így is" })
    )
    expect(await screen.findByText(hu.media.move.done)).toBeInTheDocument()
    const table = await screen.findByRole("table")
    await waitFor(() => {
      expect(within(table).queryByRole("link", { name: "docs" })).toBeNull()
    })
  })

  it("names the records that keep a folder's file, and offers no move", async () => {
    const { sent } = mountAdmin("/admin/media", undefined, () =>
      json(200, { data: KEEPERS.slice(1), total: 3 })
    )
    const dialog = await openDialog("Áthelyezés: docs")
    expect(
      await within(dialog).findByText(hu.media.references.blocked_folder)
    ).toBeInTheDocument()
    await userEvent.click(
      await within(dialog).findByRole("button", { name: "posts" })
    )
    expect(dialog).toHaveTextContent("Ide kerül: uploads/posts")
    expect(
      within(dialog).getByRole("button", { name: "Áthelyezés ide" })
    ).toBeDisabled()
    expect(sent).toEqual([])
  })

  it("shows the refusal of a name that the folder has, and lets another folder be chosen", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {})
    const { folders, sent } = mountAdmin("/admin/media?path=uploads/posts")
    folders.set("uploads/docs", [pdf("uploads/docs/Meghivo.pdf")])
    const dialog = await openDialog("Áthelyezés: Meghivo.pdf")
    await within(dialog).findByText(hu.media.references.none_file)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Vissza a szülőmappába" })
    )
    await userEvent.click(
      await within(dialog).findByRole("button", { name: "docs" })
    )
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Áthelyezés ide" })
    )
    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "Ebben a mappában már van „Meghivo.pdf” nevű elem."
    )
    // Another folder clears it.
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Vissza a szülőmappába" })
    )
    await waitFor(() => {
      expect(within(dialog).queryByRole("alert")).toBeNull()
    })
    expect(sent).toHaveLength(1)
  })
})
