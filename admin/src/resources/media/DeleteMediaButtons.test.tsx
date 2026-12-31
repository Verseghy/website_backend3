/**
 * „Törlés” of the „Médiatár” screen, of one row and of the ticked rows, and
 * the media library's „Lomtár” view (parity FILE-01, NEW-05; ADR 0111,
 * ADR 0110), mounted as `main.tsx` mounts the admin, over one `fetch` stub
 * that plays `/api/admin/auth/me`, the folders, the references, the delete,
 * the media trash and its steps. Every file, post and account is invented.
 */
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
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
import type { MediaTrashEntryResponse } from "@/bindings/MediaTrashEntryResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { overtakenRead } from "@/test/overtaken-read"

import { MAX_DELETE_PATHS, deleteOutcome } from "./DeleteMediaButtons"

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

/** A JSON answer. */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status })
}

/** A refusal's envelope. */
function refusal(error: string, params: Record<string, string | number> = {}) {
  return { error, description: "d", field: null, params }
}

/** The folder of a path. */
function parentOf(path: string): string {
  return path.slice(0, path.lastIndexOf("/"))
}

/** The account that deletes, as the trash names it. */
const DELETED_BY = {
  kind: "user",
  name: "Próba Szerkesztő",
  active: true,
} as const

/** The post of {@link MountOptions.referenced}. */
const POST: MediaReferenceResponse = {
  resource: "posts",
  id: 7,
  title: "Tanév rendje",
  date: null,
  place: null,
  trashed: false,
  blocks: false,
}

/** The banner of {@link MountOptions.kept}. */
const BANNER: MediaReferenceResponse = {
  resource: "banners",
  id: 50,
  title: "Példa Kft.",
  date: null,
  place: 2,
  trashed: false,
  blocks: true,
}

/** The references of {@link MountOptions.linked}: two that refuse nothing. */
const LINKS: MediaReferenceResponse[] = [
  { ...BANNER, blocks: false },
  { ...POST, resource: "events", id: 9, title: "Nyílt nap" },
]

/** What the server holds besides the fixed folders. */
interface MountOptions {
  /** The account's actions on `media`. */
  readonly actions?: AccessAction[]
  /** The paths that one post names. */
  readonly referenced?: readonly string[]
  /** The paths that one banner, {@link BANNER}, names. */
  readonly kept?: readonly string[]
  /** The paths that the link of {@link BANNER} and an event name. */
  readonly linked?: readonly string[]
  /**
   * The paths that somebody else has deleted by the time their references are
   * read; the folder on screen still lists them.
   */
  readonly gone?: readonly string[]
  /** Whether the references of several entries are a `500`. */
  readonly referencesFail?: boolean
  /** The items of the trash, the oldest first. */
  readonly trashed?: readonly MediaTrashEntryResponse[]
  /** How many files the folder `uploads/sok` holds. */
  readonly many?: number
}

/**
 * Mounts the admin at `entry`.
 *
 * @param entry - the address.
 * @param options - see {@link MountOptions}.
 * @returns the server's folders and trash, the bodies of the steps that
 *   were sent, by route, and the paths of each question about references.
 */
function mountAdmin(
  entry: string,
  {
    actions = ["list", "create", "edit", "delete", "restore"],
    referenced = [],
    kept = [],
    linked = [],
    gone = [],
    referencesFail = false,
    trashed = [],
    many = 0,
  }: MountOptions = {}
) {
  const me: MeResponse = {
    pid: "5d0e6a3c-1f2b-4c3d-8e4f-5a6b7c8d9e0f",
    name: DELETED_BY.name,
    email: "proba@example.test",
    scope: "admin",
    roles: [],
    permissions: ["manage media"],
    is_admin: false,
    totp_enabled: false,
    version: "2026-12-09T08:00:00.000001Z",
    access: { media: actions, trash: ["list", "restore", "purge"] },
  }
  const folders = new Map<string, MediaEntryResponse[]>([
    [
      "uploads",
      [
        folder("uploads/diaktoll"),
        folder("uploads/docs"),
        pdf("uploads/a.pdf"),
        pdf("uploads/b.pdf"),
      ],
    ],
    ["uploads/docs", [pdf("uploads/docs/terv.pdf")]],
    ["uploads/diaktoll", []],
    [
      "uploads/sok",
      Array.from({ length: many }, (_, index) =>
        pdf(`uploads/sok/${index}.pdf`)
      ),
    ],
  ])
  const trash = new Map<number, MediaTrashEntryResponse>(
    trashed.map((item) => [item.id, item])
  )
  let nextId = 41
  const sent: { route: string; body: unknown }[] = []
  const asked: string[][] = []

  /** The records that name the entry at `path`. */
  function references(path: string): MediaReferenceResponse[] {
    return [
      ...(kept.includes(path) ? [BANNER] : []),
      ...(referenced.includes(path) ? [POST] : []),
      ...(linked.includes(path) ? LINKS : []),
    ]
  }

  /** Moves the entry at `path` into the trash. */
  function remove(path: string) {
    const siblings = folders.get(parentOf(path)) ?? []
    const found = siblings.find(({ id }) => id === path)
    if (path === "uploads/diaktoll") {
      return { path, id: null, refusal: refusal("media.fixed_folder") }
    }
    if (found === undefined) {
      return { path, id: null, refusal: refusal("not_found") }
    }
    if (kept.includes(path)) {
      const params = { count: 1, ids: "50", records: "2. „Példa Kft.”" }
      return {
        path,
        id: null,
        refusal: refusal("media.named_by_banners", params),
      }
    }
    folders.set(
      parentOf(path),
      siblings.filter(({ id }) => id !== path)
    )
    nextId += 1
    trash.set(nextId, {
      id: nextId,
      path,
      name: found.name,
      kind: found.kind,
      size: found.size,
      deleted: { at: "2026-12-19T10:00:00Z", by: DELETED_BY },
    })
    return { path, id: nextId, refusal: null }
  }

  /** Brings the item `id` back to its path. */
  function restore(id: number) {
    const item = trash.get(id)
    if (item === undefined) {
      return refusal("not_found")
    }
    const siblings = folders.get(parentOf(item.path))
    if (siblings === undefined) {
      return refusal("media.restore_folder_missing", {
        folder: parentOf(item.path),
      })
    }
    trash.delete(id)
    const back = item.kind === "folder" ? folder(item.path) : pdf(item.path)
    folders.set(parentOf(item.path), [...siblings, back])
    if (item.kind === "folder" && !folders.has(item.path)) {
      // A folder comes back whole; this one held nothing more.
      folders.set(item.path, [])
    }
    return null
  }

  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const body: unknown =
      init?.body === undefined ? undefined : JSON.parse(String(init.body))
    if (url.pathname === "/api/admin/auth/me") {
      return json(200, me)
    }
    if (url.pathname === "/api/admin/media/references") {
      if (init?.method === "POST") {
        const { paths } = body as { paths: string[] }
        asked.push(paths)
        return referencesFail
          ? json(500, refusal("internal"))
          : json(200, {
              results: paths.map((path) =>
                gone.includes(path)
                  ? { path, references: null, refusal: refusal("not_found") }
                  : { path, references: references(path), refusal: null }
              ),
            })
      }
      const path = url.searchParams.get("path") ?? ""
      asked.push([path])
      const data = references(path)
      return json(200, { data, total: data.length })
    }
    if (url.pathname === "/api/admin/media/delete") {
      sent.push({ route: url.pathname, body })
      const { paths } = body as { paths: string[] }
      return json(200, { results: paths.map(remove) })
    }
    if (url.pathname === "/api/admin/media/trash") {
      const data = [...trash.values()].toReversed()
      return json(200, { data, total: data.length })
    }
    if (url.pathname === "/api/admin/media/restore") {
      sent.push({ route: url.pathname, body })
      const { ids } = body as { ids: number[] }
      return json(200, {
        results: ids.map((id) => ({
          resource: "media",
          id,
          refusal: restore(id),
        })),
      })
    }
    if (url.pathname === "/api/admin/trash/purge") {
      sent.push({ route: url.pathname, body })
      const { records } = body as { records: { id: number }[] }
      return json(200, {
        results: records.map(({ id }) => {
          const found = trash.delete(id)
          return {
            resource: "media",
            id,
            refusal: found ? null : refusal("not_found"),
          }
        }),
      })
    }
    const data = folders.get(url.searchParams.get("path") ?? "")
    return data === undefined
      ? json(404, refusal("not_found"))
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
  return { folders, trash, sent, asked, queryClient }
}

/** The table of the screen. */
async function table() {
  return within(await screen.findByRole("table"))
}

/** Opens the dialog of the row button called `name`. */
async function openDialog(name: string) {
  await userEvent.click(await screen.findByRole("button", { name }))
  return screen.findByRole("dialog")
}

/**
 * The toolbar of the ticked rows.
 *
 * @param count - how many rows it must say are ticked.
 * @returns its queries.
 */
async function toolbar(count: number) {
  const text = await screen.findByText(`${count} elem kijelölve`)
  return within(text.closest('[data-slot="card"]') as HTMLElement)
}

/**
 * The link to the media trash, in the page: the sidebar's „Lomtár” is the
 * global trash.
 *
 * @returns the link, or `null`.
 */
function trashLink() {
  return within(screen.getByRole("main")).queryByRole("link", {
    name: hu.trash.name,
  })
}

/**
 * Clicks „Visszavonás”. Not with user-event, whose pointer events sonner
 * answers with `setPointerCapture`, which jsdom does not have.
 */
async function undo() {
  fireEvent.click(
    await screen.findByRole("button", { name: hu.ra.action.undo })
  )
}

/** Ticks the row whose name is `name`. */
async function tick(name: string) {
  const row = (await table()).getByRole("row", { name: new RegExp(name) })
  await userEvent.click(within(row).getByRole("checkbox"))
}

beforeEach(() => {
  localStorage.clear()
  // sonner keeps its notifications outside React and shows those of the last
  // test again, where a test would find them in place of its own.
  toast.dismiss()
})

describe("deleteOutcome", () => {
  it("names the moved entries by path and trash id, and keeps the refused apart", () => {
    const fixed = refusal("media.fixed_folder")
    expect(
      deleteOutcome([
        { path: "uploads/a.pdf", id: 12, refusal: null },
        { path: "uploads/diaktoll", id: null, refusal: fixed },
        { path: "uploads/b.pdf", id: 13, refusal: null },
        { path: "uploads/diaktoll", id: null, refusal: fixed },
      ])
    ).toEqual({
      done: [
        { resource: "media", recordId: 12, label: "uploads/a.pdf" },
        { resource: "media", recordId: 13, label: "uploads/b.pdf" },
      ],
      refused: [
        {
          row: { resource: "media", recordId: -2, label: "uploads/diaktoll" },
          refusal: fixed,
        },
        {
          row: { resource: "media", recordId: -4, label: "uploads/diaktoll" },
          refusal: fixed,
        },
      ],
    })
  })
})

describe("„Törlés” of a row", () => {
  it("moves a file to the trash, and „Visszavonás” brings it back", async () => {
    const { sent } = mountAdmin("/admin/media")
    const dialog = await openDialog("Törlés: a.pdf")
    expect(dialog).toHaveTextContent("Ezt törlöd: uploads/a.pdf")
    expect(dialog).toHaveTextContent(hu.media.delete.consequence_file)
    expect(
      await within(dialog).findByText(hu.media.references.none_file)
    ).toBeInTheDocument()
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés" })
    )
    expect(
      await screen.findByText("A lomtárba került: „uploads/a.pdf”.")
    ).toBeInTheDocument()
    await waitFor(async () => {
      expect((await table()).queryByRole("row", { name: /a\.pdf/ })).toBeNull()
    })

    await undo()
    expect(
      await screen.findByText("Visszaállítva: „uploads/a.pdf”.")
    ).toBeInTheDocument()
    expect(
      await (await table()).findByRole("row", { name: /a\.pdf/ })
    ).toBeInTheDocument()
    expect(sent).toEqual([
      { route: "/api/admin/media/delete", body: { paths: ["uploads/a.pdf"] } },
      { route: "/api/admin/media/restore", body: { ids: [42] } },
    ])
  })

  it("reads what is on its way again", async () => {
    const { queryClient } = mountAdmin("/admin/media")
    const dialog = await openDialog("Törlés: a.pdf")
    await within(dialog).findByText(hu.media.references.none_file)
    const pages = [
      overtakenRead(queryClient, [
        "media",
        "getList",
        { filter: { path: "uploads/docs" } },
      ]),
      overtakenRead(queryClient, ["trash", "getList", { filter: {} }]),
    ]
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés" })
    )
    await screen.findByText("A lomtárba került: „uploads/a.pdf”.")
    for (const page of pages) {
      await page.expectNewAnswer()
    }
  })

  it("names the places that link a folder's files and asks to confirm", async () => {
    const { sent } = mountAdmin("/admin/media", {
      referenced: ["uploads/docs"],
    })
    const dialog = await openDialog("Törlés: docs")
    expect(dialog).toHaveTextContent(hu.media.delete.consequence_folder)
    expect(
      await within(dialog).findByText("A mappa fájljai 1 helyen szerepelnek.")
    ).toBeInTheDocument()
    expect(dialog).toHaveTextContent("Bejegyzés: Tanév rendje")
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés így is" })
    )
    expect(
      await screen.findByText("A lomtárba került: „uploads/docs”.")
    ).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("names the banner that keeps a file, and offers no delete", async () => {
    const { sent } = mountAdmin("/admin/media", {
      kept: ["uploads/a.pdf"],
      referenced: ["uploads/a.pdf"],
    })
    const dialog = await openDialog("Törlés: a.pdf")
    expect(
      await within(dialog).findByText(hu.media.references.blocked_file)
    ).toBeInTheDocument()
    expect(dialog).toHaveTextContent("Partnerbanner: 2. „Példa Kft.”")
    expect(
      within(dialog).getByRole("button", { name: "Törlés" })
    ).toBeDisabled()
    expect(sent).toEqual([])
  })

  it("deletes a file that a banner's link and an event name, after the warning", async () => {
    const { sent } = mountAdmin("/admin/media", { linked: ["uploads/a.pdf"] })
    const dialog = await openDialog("Törlés: a.pdf")
    expect(
      await within(dialog).findByText("Ez a fájl 2 helyen szerepel.")
    ).toBeInTheDocument()
    expect(dialog).toHaveTextContent("Partnerbanner linkje: 2. „Példa Kft.”")
    expect(dialog).toHaveTextContent("Esemény: Nyílt nap")
    expect(dialog).not.toHaveTextContent(hu.media.references.blocked_hint)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés így is" })
    )
    expect(
      await screen.findByText("A lomtárba került: „uploads/a.pdf”.")
    ).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("says of one banner that its image keeps the file and its link does not", async () => {
    mountAdmin("/admin/media", {
      kept: ["uploads/docs"],
      linked: ["uploads/docs"],
    })
    const dialog = await openDialog("Törlés: docs")
    const warning = within(dialog).getByRole("status")
    expect(
      await within(warning).findByText(hu.media.references.blocked_folder)
    ).toBeInTheDocument()
    expect(
      within(warning).getByText(hu.media.references.linked_folder)
    ).toBeInTheDocument()
    expect(
      within(warning)
        .getAllByRole("list")
        .map((list) => list.textContent)
    ).toEqual([
      "Partnerbanner: 2. „Példa Kft.”",
      "Partnerbanner linkje: 2. „Példa Kft.”Esemény: Nyílt nap",
    ])
    expect(
      within(dialog).getByRole("button", { name: "Törlés" })
    ).toBeDisabled()
  })

  it("is offered only with the delete action, and the trash with restore", async () => {
    mountAdmin("/admin/media", { actions: ["list", "create", "edit"] })
    await screen.findByRole("button", { name: "URL másolása: a.pdf" })
    expect(screen.queryByRole("button", { name: /^Törlés/ })).toBeNull()
    expect(trashLink()).toBeNull()
  })
})

describe("„Törlés” of the ticked rows", () => {
  it("asks once, moves what it may, names the refused and undoes the rest", async () => {
    const { sent } = mountAdmin("/admin/media", {
      referenced: ["uploads/b.pdf"],
      linked: ["uploads/b.pdf"],
    })
    await tick("a\\.pdf")
    await tick("b\\.pdf")
    await tick("diaktoll")
    await userEvent.click(
      (await toolbar(3)).getByRole("button", { name: "Törlés" })
    )
    const dialog = await screen.findByRole("dialog")
    expect(dialog).toHaveTextContent("A kijelölt elemeket törlöd (3).")
    expect(
      await within(dialog).findByText(hu.media.delete.references)
    ).toBeInTheDocument()
    expect(dialog).toHaveTextContent("uploads/b.pdf: 3 helyen")
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés így is" })
    )
    expect(
      await screen.findByText("2 elem a lomtárba került.")
    ).toBeInTheDocument()
    expect(screen.getByText(hu.trash.delete.refused)).toBeInTheDocument()
    expect(
      screen.getByText(
        `Fájl: uploads/diaktoll – ${hu.errors["media.fixed_folder"]}`
      )
    ).toBeInTheDocument()
    await undo()
    await screen.findByText("2 elem visszaállítva.")
    expect(sent.map(({ body }) => body)).toEqual([
      { paths: ["uploads/diaktoll", "uploads/a.pdf", "uploads/b.pdf"] },
      // The last one first.
      { ids: [43, 42] },
    ])
  })

  it("says which entries stay for a banner, deletes the others and names the refused", async () => {
    const { sent } = mountAdmin("/admin/media", {
      kept: ["uploads/b.pdf"],
      referenced: ["uploads/b.pdf"],
      linked: ["uploads/b.pdf"],
    })
    await tick("a\\.pdf")
    await tick("b\\.pdf")
    await userEvent.click(
      (await toolbar(2)).getByRole("button", { name: "Törlés" })
    )
    const dialog = await screen.findByRole("dialog")
    expect(
      await within(dialog).findByText(hu.media.delete.kept)
    ).toBeInTheDocument()
    expect(dialog).toHaveTextContent(
      "uploads/b.pdf (Partnerbanner: 2. „Példa Kft.”)"
    )
    expect(dialog).toHaveTextContent(hu.media.references.blocked_hint)
    // The links to the kept entry go on working: no reason to ask again.
    expect(dialog).not.toHaveTextContent(hu.media.delete.references)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés" })
    )
    expect(
      await screen.findByText("A lomtárba került: „uploads/a.pdf”.")
    ).toBeInTheDocument()
    expect(
      screen.getByText(
        /^Fájl: uploads\/b\.pdf – .*1 partnerbanner használja.* 2\. „Példa Kft\.”$/
      )
    ).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("offers no delete when every ticked entry stays", async () => {
    mountAdmin("/admin/media", { kept: ["uploads/a.pdf", "uploads/b.pdf"] })
    await tick("a\\.pdf")
    await tick("b\\.pdf")
    await userEvent.click(
      (await toolbar(2)).getByRole("button", { name: "Törlés" })
    )
    const dialog = await screen.findByRole("dialog")
    await within(dialog).findByText(hu.media.delete.kept)
    expect(
      within(dialog).getByRole("button", { name: "Törlés" })
    ).toBeDisabled()
  })

  it("reads the records of a hundred entries in one request", async () => {
    const { asked } = mountAdmin("/admin/media?path=uploads/sok", {
      many: MAX_DELETE_PATHS,
      linked: ["uploads/sok/99.pdf"],
    })
    await (await table()).findByRole("row", { name: /^.*99\.pdf/ })
    await userEvent.click(
      screen.getByRole("checkbox", { name: "Összes kijelölése" })
    )
    await userEvent.click(
      (await toolbar(MAX_DELETE_PATHS)).getByRole("button", { name: "Törlés" })
    )
    const dialog = await screen.findByRole("dialog")
    expect(
      await within(dialog).findByText("uploads/sok/99.pdf: 2 helyen")
    ).toBeInTheDocument()
    expect(asked).toHaveLength(1)
    expect(asked[0].toSorted()).toEqual(
      Array.from(
        { length: MAX_DELETE_PATHS },
        (_, index) => `uploads/sok/${index}.pdf`
      ).toSorted()
    )
  })

  it("tells of the others when an entry is gone, and still deletes", async () => {
    const { sent } = mountAdmin("/admin/media", {
      gone: ["uploads/docs"],
      kept: ["uploads/b.pdf"],
      linked: ["uploads/a.pdf"],
    })
    await tick("docs")
    await tick("a\\.pdf")
    await tick("b\\.pdf")
    await userEvent.click(
      (await toolbar(3)).getByRole("button", { name: "Törlés" })
    )
    const dialog = await screen.findByRole("dialog")
    expect(
      await within(dialog).findByText(hu.media.delete.references_failed)
    ).toBeInTheDocument()
    expect(dialog).toHaveTextContent(
      "uploads/b.pdf (Partnerbanner: 2. „Példa Kft.”)"
    )
    expect(dialog).toHaveTextContent("uploads/a.pdf: 2 helyen")
    expect(dialog).not.toHaveTextContent(hu.media.delete.references_none)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés így is" })
    )
    await waitFor(() => {
      expect(sent).toEqual([
        {
          route: "/api/admin/media/delete",
          body: { paths: ["uploads/docs", "uploads/a.pdf", "uploads/b.pdf"] },
        },
      ])
    })
  })

  it("leaves the delete possible when the records cannot be read", async () => {
    // ra-core logs every failed request.
    vi.spyOn(console, "error").mockImplementation(() => {})
    const { sent, asked } = mountAdmin("/admin/media", {
      referencesFail: true,
      kept: ["uploads/b.pdf"],
    })
    await tick("a\\.pdf")
    await tick("b\\.pdf")
    await userEvent.click(
      (await toolbar(2)).getByRole("button", { name: "Törlés" })
    )
    const dialog = await screen.findByRole("dialog")
    expect(
      await within(dialog).findByText(hu.media.delete.references_failed)
    ).toBeInTheDocument()
    expect(dialog).not.toHaveTextContent(hu.media.delete.references_none)
    // A failure is shown at once and not asked again.
    expect(asked).toEqual([["uploads/a.pdf", "uploads/b.pdf"]])
    // The server decides, and refuses what a record keeps.
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Törlés" })
    )
    expect(
      await screen.findByText("A lomtárba került: „uploads/a.pdf”.")
    ).toBeInTheDocument()
    expect(sent).toHaveLength(1)
  })

  it("says how many one delete takes instead of offering more", async () => {
    mountAdmin("/admin/media?path=uploads/sok", { many: MAX_DELETE_PATHS + 1 })
    await (await table()).findByRole("row", { name: /^.*100\.pdf/ })
    await userEvent.click(
      screen.getByRole("checkbox", { name: "Összes kijelölése" })
    )
    const bar = await toolbar(MAX_DELETE_PATHS + 1)
    expect(
      bar.getByText(
        "Egyszerre legfeljebb 100 elem törölhető. Szűkítsd a kijelölést!"
      )
    ).toBeInTheDocument()
    expect(bar.queryByRole("button", { name: "Törlés" })).toBeNull()
  })
})

describe("„Lomtár” of the media library", () => {
  it("lists the items, restores one and names a folder that is gone", async () => {
    const { trash, folders, sent } = mountAdmin("/admin/media")
    // Two deletes: a file, then its folder.
    await userEvent.click(
      await (await table()).findByRole("link", { name: "docs" })
    )
    await userEvent.click(
      within(await openDialog("Törlés: terv.pdf")).getByRole("button", {
        name: "Törlés",
      })
    )
    await screen.findByText("A lomtárba került: „uploads/docs/terv.pdf”.")
    folders.set(
      "uploads",
      (folders.get("uploads") ?? []).filter(({ id }) => id !== "uploads/docs")
    )
    folders.delete("uploads/docs")
    trash.set(50, {
      id: 50,
      path: "uploads/docs",
      name: "docs",
      kind: "folder",
      size: null,
      deleted: { at: "2026-12-19T10:05:00Z", by: DELETED_BY },
    })
    toast.dismiss()

    await waitFor(() => {
      expect(trashLink()).not.toBeNull()
    })
    await userEvent.click(trashLink() as HTMLElement)
    expect(
      await screen.findByRole("heading", { name: hu.media.trash.title })
    ).toBeInTheDocument()
    const rows = (await table()).getAllByRole("row").slice(1)
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining("uploads/docs"),
      expect.stringContaining("uploads/docs/terv.pdf"),
    ])
    expect(rows[1]).toHaveTextContent(DELETED_BY.name)

    // The file first: its folder is gone.
    await userEvent.click(
      within(rows[1]).getByRole("button", { name: hu.trash.restore.action })
    )
    expect(
      await screen.findByText(
        /Már nincs meg a mappa, amelyben volt: uploads\/docs\./
      )
    ).toBeInTheDocument()
    expect(sent.at(-1)).toEqual({
      route: "/api/admin/media/restore",
      body: { ids: [42] },
    })
    // No permanent delete without the `purge` action.
    expect(
      screen.queryByRole("button", { name: hu.trash.purge.action })
    ).toBeNull()

    // The folder comes back, and leaves the trash's list.
    await userEvent.click(
      within(rows[0]).getByRole("button", { name: hu.trash.restore.action })
    )
    expect(
      await screen.findByText("Visszaállítva: „uploads/docs”.")
    ).toBeInTheDocument()
    await waitFor(async () => {
      expect((await table()).getAllByRole("row")).toHaveLength(2)
    })
    expect(folders.get("uploads")?.map(({ id }) => id)).toContain(
      "uploads/docs"
    )
  })

  it("restores the ticked items the latest deletion first, a folder before a file from it", async () => {
    const { folders, sent } = mountAdmin("/admin/media/trash", {
      trashed: [
        {
          id: 42,
          path: "uploads/docs/terv.pdf",
          name: "terv.pdf",
          kind: "pdf",
          size: 1536,
          deleted: { at: "2026-12-19T10:00:00Z", by: DELETED_BY },
        },
        {
          id: 50,
          path: "uploads/docs",
          name: "docs",
          kind: "folder",
          size: null,
          deleted: { at: "2026-12-19T10:05:00Z", by: DELETED_BY },
        },
      ],
    })
    // Both are in the trash: the folder is gone from the library.
    folders.set(
      "uploads",
      (folders.get("uploads") ?? []).filter(({ id }) => id !== "uploads/docs")
    )
    folders.delete("uploads/docs")

    const rows = (await table()).getAllByRole("row").slice(1)
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining("uploads/docs"),
      expect.stringContaining("uploads/docs/terv.pdf"),
    ])
    for (const row of rows) {
      await userEvent.click(within(row).getByRole("checkbox"))
    }
    await userEvent.click(
      (await toolbar(2)).getByRole("button", { name: hu.trash.restore.action })
    )
    expect(await screen.findByText("2 elem visszaállítva.")).toBeInTheDocument()
    expect(sent).toEqual([
      { route: "/api/admin/media/restore", body: { ids: [50, 42] } },
    ])
    expect(folders.get("uploads/docs")?.map(({ id }) => id)).toEqual([
      "uploads/docs/terv.pdf",
    ])
  })

  it("deletes an item for good, for an account with the purge action", async () => {
    const { sent } = mountAdmin("/admin/media/trash", {
      actions: ["list", "delete", "restore", "purge"],
      trashed: [
        {
          id: 7,
          path: "uploads/régi.pdf",
          name: "régi.pdf",
          kind: "pdf",
          size: 10,
          deleted: { at: "2026-12-19T10:00:00Z", by: DELETED_BY },
        },
      ],
    })
    const row = await (await table()).findByRole("row", { name: /régi\.pdf/ })
    await userEvent.click(
      within(row).getByRole("button", { name: hu.trash.purge.action })
    )
    const dialog = await screen.findByRole("dialog")
    expect(dialog).toHaveTextContent("Végleg törlöd ezt: „uploads/régi.pdf”?")
    expect(dialog).toHaveTextContent(hu.trash.purge.media_consequence)
    await userEvent.click(
      within(dialog).getByRole("button", { name: hu.trash.purge.action })
    )
    expect(
      await screen.findByText("Véglegesen törölve: „uploads/régi.pdf”.")
    ).toBeInTheDocument()
    expect(sent).toEqual([
      {
        route: "/api/admin/trash/purge",
        body: { records: [{ resource: "media", id: 7 }] },
      },
    ])
    expect(await screen.findByText(hu.media.trash.empty)).toBeInTheDocument()
  })
})
