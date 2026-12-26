/**
 * The „Információk menü” screen (parity MENU-01, MENU-03; ADR 0018 §3.4)
 * mounted as `main.tsx` mounts the admin, over one `fetch` stub that plays
 * `/api/admin/auth/me` and the menu items' routes, and keeps the items that
 * a save sends, so the tree read after it shows them. The order of the tree
 * is the server's (`tests/requests/admin_menu_items.rs`; `e2e/menu-items.spec.ts`
 * against backend3); the forms in the pane are tested in
 * `MenuItemForm.test.tsx`, the generic tree in
 * `src/components/tree/Tree.test.tsx` and the generic screen around it in
 * `src/components/tree/TreeWithDetails.test.tsx`. These tests check what
 * the menu's screen shows, what it asks for, and where its links and
 * buttons lead, with the real forms in its pane and their parent picker,
 * which offers the menücsoportok of the tree, a move with „Le”, and moves
 * with „Beljebb” and „Kijjebb” under the menu's two levels, with the badges
 * and the menücsoport in the open item's form while the server's answer is
 * still held back; the test setup fails a test on a missing Hungarian key.
 * The move buttons' access gate and their focus are tested in
 * `src/components/tree/MoveButtons.test.tsx`.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { newChildSearch } from "@/components/tree/TreeWithDetails"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"

/** What every invented item shares. */
const BASE = {
  page_id: null,
  page_title: null,
  page_hidden: false,
  link: null,
  parent_id: null,
  parent_name: null,
  version: "2026-12-02T08:00:00.000001Z",
  updated_at: "2026-12-02T08:00:00.000001Z",
} as const

/**
 * The invented menu, in the server's order: two menücsoportok, the first
 * with an external link and a page link to a hidden page, the second empty.
 */
const ITEMS: readonly MenuItemResponse[] = [
  {
    ...BASE,
    id: 1,
    name: "Rólunk",
    kind: "internal_link",
    link: "/rolunk",
    position: 0,
  },
  {
    ...BASE,
    id: 4,
    name: "Tanulóknak",
    kind: "internal_link",
    link: "/tanuloknak",
    position: 1,
  },
  {
    ...BASE,
    id: 2,
    name: "Partner",
    kind: "external_link",
    link: "https://example.org/<b>partner</b>",
    parent_id: 1,
    parent_name: "Rólunk",
    position: 0,
  },
  {
    ...BASE,
    id: 3,
    name: "Beiskolázás",
    kind: "page_link",
    page_id: 5,
    page_title: "Felvételi tájékoztató",
    page_hidden: true,
    parent_id: 1,
    parent_name: "Rólunk",
    position: 1,
  },
]

/** All that an account with `edit menu` may do with the menu items. */
const ALL_ACTIONS = [
  "list",
  "show",
  "create",
  "edit",
  "delete",
  "restore",
  "history",
] as const

/** How the list of the trash sends when and by whom an item was deleted. */
const DELETION = {
  at: "2026-12-11T09:00:00Z",
  by: { kind: "user", name: "Próba Adminisztrátor", active: true },
} as const

/**
 * An invented account with `edit menu`.
 *
 * @param actions - what the access map offers on the menu items.
 * @returns its `/auth/me` answer.
 */
const me = (
  actions: readonly (typeof ALL_ACTIONS)[number][] = ALL_ACTIONS
): MeResponse => ({
  pid: "3e7a9c51-2b4d-4f86-a0c1-9d5e7f1b3a26",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit menu"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { menu_items: [...actions], pages: ["list", "show"] },
})

/** The tree route. */
const TREE = "/api/admin/menu-items/tree"

/** Options of {@link mountMenu}. */
interface MountOptions {
  /** The initial path. */
  readonly entry?: string
  /** The stored items. */
  readonly items?: readonly MenuItemResponse[]
  /** What the access map offers on the menu items. */
  readonly actions?: readonly (typeof ALL_ACTIONS)[number][]
  /** How many reads of the tree fail with a `500` before one is answered. */
  readonly failures?: number
  /** The items in the trash. */
  readonly trashed?: readonly MenuItemResponse[]
  /** What each move's answer waits for. */
  readonly beforeMoveAnswer?: () => Promise<void>
  /** The answer to every move, which then moves nothing. */
  readonly refuseMove?: () => Response
}

/**
 * Mounts the admin, signed in, over a stub that keeps the menu items: a
 * create appends one to its menücsoport, an edit renames one.
 *
 * @param options - see {@link MountOptions}.
 * @returns the memory router, the stored items, which a test changes as
 *   another person would, the tree reads, the reads of single items and the
 *   saves so far.
 */
function mountMenu({
  entry = "/admin/menu_items",
  items = ITEMS,
  actions,
  failures = 0,
  trashed: inTrash = [],
  beforeMoveAnswer = async () => undefined,
  refuseMove,
}: MountOptions = {}) {
  const stored = [...items]
  const trashed = [...inTrash]
  const saves: [string, unknown][] = []
  const itemReads: number[] = []
  let treeReads = 0
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const method = init?.method ?? "GET"
    if (method === "DELETE" || url.pathname.endsWith("/restore")) {
      // The trash's steps (MENU-01), which send no body: a delete takes the
      // item out of the tree, or is refused while live items are under it;
      // a restore puts it back last into its menücsoport.
      saves.push([`${method} ${url.pathname}`, null])
      const id = Number(/\/menu-items\/(\d+)/.exec(url.pathname)?.[1])
      if (method === "DELETE") {
        if (stored.some((each) => each.parent_id === id)) {
          return Response.json(
            {
              error: "menu.has_children",
              description: "x",
              field: null,
              params: { count: 2, items: "„Partner”, „Beiskolázás”" },
            },
            { status: 409 }
          )
        }
        const at = stored.findIndex((each) => each.id === id)
        const [deleted] = stored.splice(at, 1)
        trashed.push({ ...deleted, deleted: DELETION })
        return Response.json(deleted)
      }
      const at = trashed.findIndex((each) => each.id === id)
      const [restored] = trashed.splice(at, 1)
      // The server's restore: the item last among the live items of its
      // parent, without its deletion.
      const back = {
        ...restored,
        position: stored.filter((each) => each.parent_id === restored.parent_id)
          .length,
      }
      delete back.deleted
      stored.push(back)
      return Response.json(back)
    }
    if (method !== "GET") {
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>
      saves.push([`${method} ${url.pathname}`, body])
      const moved = /^\/api\/admin\/menu-items\/(\d+)\/move$/.exec(url.pathname)
      if (method === "POST" && moved !== null && refuseMove !== undefined) {
        await beforeMoveAnswer()
        return refuseMove()
      }
      if (method === "POST" && moved !== null) {
        // The server's move: the item at the clamped index of its new
        // parent's list, both lists renumbered, and the whole tree in the
        // answer.
        const at = stored.findIndex(({ id }) => id === Number(moved[1]))
        const parentId = body.parentId as number | null
        const parent = stored.find(({ id }) => id === parentId)
        const before = stored[at].parent_id
        stored[at] = {
          ...stored[at],
          parent_id: parentId,
          parent_name: parent?.name ?? null,
        }
        const listOf = (parentOf: number | null) =>
          stored
            .filter(
              (each) => each.parent_id === parentOf && each !== stored[at]
            )
            .sort((a, b) => a.position - b.position)
        const list = listOf(parentId)
        list.splice(
          Math.max(0, Math.min(Number(body.index), list.length)),
          0,
          stored[at]
        )
        const lists = before === parentId ? [list] : [list, listOf(before)]
        for (const renumbered of lists) {
          renumbered.forEach((each, position) => {
            stored[stored.indexOf(each)] = { ...each, position }
          })
        }
        const answer = { data: [...stored], total: stored.length }
        await beforeMoveAnswer()
        return Response.json(answer)
      }
      if (method === "POST") {
        const parent = stored.find(({ id }) => id === body.parent_id)
        const created: MenuItemResponse = {
          ...BASE,
          id: 9,
          name: String(body.name),
          kind: "internal_link",
          link: String(body.link),
          parent_id: parent?.id ?? null,
          parent_name: parent?.name ?? null,
          position: stored.filter((item) => item.parent_id === body.parent_id)
            .length,
        }
        stored.push(created)
        return Response.json(created, { status: 201 })
      }
      const index = stored.findIndex(
        ({ id }) => url.pathname === `/api/admin/menu-items/${String(id)}`
      )
      stored[index] = { ...stored[index], name: String(body.name) }
      return Response.json(stored[index])
    }
    if (
      url.pathname === "/api/admin/menu-items" &&
      url.searchParams.get("trashed") === "true"
    ) {
      return Response.json({ data: trashed, total: trashed.length })
    }
    if (url.pathname === TREE) {
      treeReads += 1
      if (treeReads <= failures) {
        return Response.json(
          { error: "internal", description: "x", field: null, params: {} },
          { status: 500 }
        )
      }
      return Response.json({ data: stored, total: stored.length })
    }
    const item = stored.find(
      ({ id }) => url.pathname === `/api/admin/menu-items/${String(id)}`
    )
    if (item !== undefined) {
      itemReads.push(item.id)
      return Response.json(item)
    }
    // The empty history panel of an item's edit form.
    if (
      /^\/api\/admin\/menu-items\/\d+\/(revisions|activity)$/.test(url.pathname)
    ) {
      return Response.json({ data: [], total: 0 })
    }
    switch (url.pathname) {
      case "/api/admin/auth/me":
        return Response.json(me(actions))
      // The page picker of a page link's edit form, which reads its page.
      case "/api/admin/pages":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${url.pathname}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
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
        queryClient={new QueryClient()}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return { router, stored, saves, itemReads, treeReads: () => treeReads }
}

const { page_hidden, page_hidden_help, tree } = hu.resources.menu_items

/**
 * The tree's landmark, once it is on screen.
 *
 * @returns the landmark.
 */
const findTree = () => screen.findByRole("navigation", { name: tree.label })

/**
 * The links of the tree's items, without the new-item buttons beside them.
 *
 * @param nav - the tree's landmark.
 * @returns the links, in document order.
 */
const itemLinks = (nav: HTMLElement) =>
  within(nav)
    .getAllByRole("link")
    .filter((link) =>
      /\/menu_items\/\d+$/.test(link.getAttribute("href") ?? "")
    )

/**
 * The label of a menücsoport's new-item button.
 *
 * @param name - the menücsoport's name.
 * @returns the label.
 */
const newChild = (name: string) => tree.new_child.replace("%{name}", name)

/**
 * The radio button of the parent picker in the create form.
 *
 * @param name - a menücsoport's name, or „Felső szint”.
 * @returns the button, once the picker shows the tree.
 */
const parentOption = async (name: string) =>
  within(
    await screen.findByRole("radiogroup", {
      name: hu.resources.menu_items.fields.parent_id,
    })
  ).getByRole("radio", { name })

/** The top level's button in the parent picker. */
const TOP_LEVEL = hu.resources.menu_items.top_level

/**
 * The label of a node's expand button.
 *
 * @param name - the node's name.
 * @returns the label.
 */
const toggle = (name: string) => hu.tree.toggle.replace("%{name}", name)

beforeEach(() => {
  // Both outlive a test: ra-core's stored parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("the „Információk menü” tree", () => {
  it("shows the menücsoportok with their items in the public menu's order, where each leads, and the badges", async () => {
    const { treeReads } = mountMenu()
    const nav = await findTree()
    expect(
      screen.getByRole("heading", { name: "Információk menü" })
    ).toBeInTheDocument()
    const links = itemLinks(nav)
    expect(links.map((link) => link.textContent)).toEqual([
      "Rólunk",
      "Partner",
      "Beiskolázás",
      "Tanulóknak",
    ])
    expect(links.map((link) => link.getAttribute("href"))).toEqual([
      "/admin/menu_items/1",
      "/admin/menu_items/2",
      "/admin/menu_items/3",
      "/admin/menu_items/4",
    ])
    // The items sit in the list of their menücsoport.
    const group = within(nav).getByRole("button", { name: toggle("Rólunk") })
    expect(group).toHaveAttribute("aria-expanded", "true")
    const children = document.getElementById(
      group.getAttribute("aria-controls") ?? ""
    )
    expect(
      within(children as HTMLElement)
        .getAllByRole("link")
        .map((link) => link.textContent)
    ).toEqual(["Partner", "Beiskolázás"])
    // Where each leads: the link as text, markup included, or the page.
    expect(within(nav).getByText("/rolunk")).toBeInTheDocument()
    expect(
      within(nav).getByText("https://example.org/<b>partner</b>")
    ).toBeInTheDocument()
    expect(within(nav).getByText("Felvételi tájékoztató")).toBeInTheDocument()
    // „Rejtett oldal” on the hidden page's item, „Üres menücsoport” on the
    // top-level item without items, each with its reason.
    expect(within(nav).getByText(page_hidden)).toHaveAttribute(
      "title",
      page_hidden_help
    )
    const empty = within(nav).getAllByText(tree.no_children)
    expect(empty).toHaveLength(1)
    expect(empty[0]).toHaveAttribute("title", tree.no_children_help)
    expect(empty[0].closest("li")).toHaveTextContent("Tanulóknak")
    // Nothing chosen yet.
    expect(screen.getByText(tree.pick)).toBeInTheDocument()
    expect(treeReads()).toBe(1)
  })

  it("offers a new item on the top level and in each menücsoport, but none under an item: the menu has two levels", async () => {
    mountMenu()
    const nav = await findTree()
    expect(
      await screen.findByRole("link", { name: tree.new_top_level })
    ).toHaveAttribute("href", "/admin/menu_items/create")
    expect(
      await within(nav).findByRole("link", { name: newChild("Rólunk") })
    ).toHaveAttribute("href", `/admin/menu_items/create${newChildSearch(1)}`)
    expect(
      within(nav).getByRole("link", { name: newChild("Tanulóknak") })
    ).toBeInTheDocument()
    expect(
      within(nav).queryByRole("link", { name: newChild("Partner") })
    ).toBeNull()
  })

  it("offers no new item to an account that may not create one", async () => {
    mountMenu({ actions: ["list", "show", "edit", "history"] })
    const nav = await findTree()
    await within(nav).findByRole("link", { name: "Partner" })
    expect(screen.queryByRole("link", { name: tree.new_top_level })).toBeNull()
    expect(
      within(nav).queryByRole("link", { name: newChild("Rólunk") })
    ).toBeNull()
  })

  it("opens an item's edit form beside the tree and marks the item, and reads the tree again after a save", async () => {
    const { router, saves, treeReads } = mountMenu()
    const nav = await findTree()
    await userEvent.click(within(nav).getByRole("link", { name: "Partner" }))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/menu_items/2")
    })
    expect(
      await screen.findByRole("heading", {
        name: "Menüpont szerkesztése: Partner",
      })
    ).toBeInTheDocument()
    expect(within(nav).getByRole("link", { name: "Partner" })).toHaveAttribute(
      "aria-current",
      "page"
    )
    expect(
      within(nav).getByRole("link", { name: "Rólunk" })
    ).not.toHaveAttribute("aria-current")
    // One breadcrumb, the screen's: the form's own would replace it.
    const crumbs = screen.getByRole("navigation", {
      name: hu.kit.breadcrumb.label,
    })
    expect(crumbs).toHaveTextContent("Információk menü")
    expect(crumbs).not.toHaveTextContent("Partner")
    const name = await screen.findByRole("textbox", { name: /^Név/ })
    await userEvent.clear(name)
    await userEvent.type(name, "Partnerek")
    await userEvent.click(
      screen.getByRole("button", { name: hu.app.form.save_and_edit })
    )
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /api/admin/menu-items/2",
          expect.objectContaining({ name: "Partnerek" }),
        ],
      ])
    })
    await within(nav).findByRole("link", { name: "Partnerek" })
    expect(treeReads()).toBe(2)
  })

  it("opens the create form with the menücsoport chosen, and shows the saved item in it", async () => {
    const { router, saves } = mountMenu()
    const nav = await findTree()
    await userEvent.click(
      await within(nav).findByRole("link", { name: newChild("Rólunk") })
    )
    expect(
      await screen.findByRole("heading", { name: "Menüpont létrehozása" })
    ).toBeInTheDocument()
    // The parent picker holds the menücsoport.
    await waitFor(async () => {
      expect(await parentOption("Rólunk")).toBeChecked()
    })
    await userEvent.type(
      await screen.findByRole("textbox", { name: /^Név/ }),
      "Hírek"
    )
    await userEvent.click(
      screen.getByRole("radio", {
        name: hu.enums.menu_item_kind.internal_link,
      })
    )
    await userEvent.type(
      screen.getByRole("textbox", { name: /^Link/ }),
      "/hirek"
    )
    // The save makes ra-core read the menu items' queries again, and
    // react-query cancels such a read that is still open; under jsdom ra-core logs that abort, as a browser never
    // does (`MenuItemForm.test.tsx` says why). This test accepts exactly
    // that.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    await userEvent.click(
      screen.getByRole("button", { name: hu.app.form.save_and_back })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/menu_items")
    })
    for (const call of consoleError.mock.calls) {
      expect(call).toEqual([expect.objectContaining({ name: "AbortError" })])
    }
    expect(saves).toEqual([
      [
        "POST /api/admin/menu-items",
        {
          name: "Hírek",
          kind: "internal_link",
          page_id: null,
          link: "/hirek",
          parent_id: 1,
        },
      ],
    ])
    const group = within(nav).getByRole("button", { name: toggle("Rólunk") })
    const children = document.getElementById(
      group.getAttribute("aria-controls") ?? ""
    )
    await waitFor(() => {
      expect(
        within(children as HTMLElement)
          .getAllByRole("link", { name: /^(Partner|Beiskolázás|Hírek)$/ })
          .map((link) => link.textContent)
      ).toEqual(["Partner", "Beiskolázás", "Hírek"])
    })
  })

  it("opens the create form for the top level from the header", async () => {
    const { router } = mountMenu({ entry: "/admin/menu_items/2" })
    await screen.findByRole("heading", {
      name: "Menüpont szerkesztése: Partner",
    })
    await userEvent.click(
      await screen.findByRole("link", { name: tree.new_top_level })
    )
    expect(
      await screen.findByRole("heading", { name: "Menüpont létrehozása" })
    ).toBeInTheDocument()
    expect(router.state.location.search).toBe("")
    expect(await parentOption(TOP_LEVEL)).toBeChecked()
    // No item is marked while a new one is being made.
    expect(
      within(await findTree())
        .getAllByRole("link")
        .filter((link) => link.hasAttribute("aria-current"))
    ).toEqual([])
  })

  it("opens a new create form for each menücsoport's button, so the item goes into the last one chosen", async () => {
    const { router, saves } = mountMenu()
    const nav = await findTree()
    await userEvent.click(
      await within(nav).findByRole("link", { name: newChild("Rólunk") })
    )
    await waitFor(async () => {
      expect(await parentOption("Rólunk")).toBeChecked()
    })
    // ra-core's form reads the parent of the address only when it mounts:
    // the same form would keep Rólunk here.
    await userEvent.click(
      within(nav).getByRole("link", { name: newChild("Tanulóknak") })
    )
    await waitFor(async () => {
      expect(await parentOption("Tanulóknak")).toBeChecked()
    })
    expect(await parentOption("Rólunk")).not.toBeChecked()
    await userEvent.type(
      await screen.findByRole("textbox", { name: /^Név/ }),
      "Órarend"
    )
    await userEvent.click(
      screen.getByRole("radio", {
        name: hu.enums.menu_item_kind.internal_link,
      })
    )
    await userEvent.type(
      screen.getByRole("textbox", { name: /^Link/ }),
      "/orarend"
    )
    // The aborted reads of the save, as in the test above.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    await userEvent.click(
      screen.getByRole("button", { name: hu.app.form.save_and_back })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/menu_items")
    })
    for (const call of consoleError.mock.calls) {
      expect(call).toEqual([expect.objectContaining({ name: "AbortError" })])
    }
    expect(saves).toEqual([
      [
        "POST /api/admin/menu-items",
        expect.objectContaining({ name: "Órarend", parent_id: 4 }),
      ],
    ])
  })

  it("leaves the parent empty when the header's button follows a menücsoport's", async () => {
    const { router } = mountMenu()
    const nav = await findTree()
    await userEvent.click(
      await within(nav).findByRole("link", { name: newChild("Rólunk") })
    )
    await waitFor(async () => {
      expect(await parentOption("Rólunk")).toBeChecked()
    })
    await userEvent.click(
      screen.getByRole("link", { name: tree.new_top_level })
    )
    await waitFor(async () => {
      expect(await parentOption(TOP_LEVEL)).toBeChecked()
    })
    expect(await parentOption("Rólunk")).not.toBeChecked()
    expect(router.state.location.search).toBe("")
  })

  it("offers no new item, and no „Üres menücsoport”, on a live item whose menücsoport is in the trash", async () => {
    mountMenu({
      items: [
        ...ITEMS,
        {
          ...BASE,
          id: 6,
          name: "Árva",
          kind: "internal_link",
          link: "/arva",
          parent_id: 99,
          parent_name: "Törölt",
          position: 0,
        },
      ],
    })
    const nav = await findTree()
    // On the top level, by its position among its own siblings.
    expect(itemLinks(nav).map((link) => link.textContent)).toEqual([
      "Rólunk",
      "Partner",
      "Beiskolázás",
      "Árva",
      "Tanulóknak",
    ])
    await within(nav).findByRole("link", { name: newChild("Tanulóknak") })
    expect(
      within(nav).queryByRole("link", { name: newChild("Árva") })
    ).toBeNull()
    expect(within(nav).getAllByText(tree.no_children)).toHaveLength(1)
  })

  it("collapses and expands a menücsoport", async () => {
    mountMenu()
    const nav = await findTree()
    const group = within(nav).getByRole("button", { name: toggle("Rólunk") })
    await userEvent.click(group)
    expect(group).toHaveAttribute("aria-expanded", "false")
    expect(within(nav).getByText("Partner")).not.toBeVisible()
    await userEvent.click(group)
    expect(within(nav).getByText("Partner")).toBeVisible()
  })

  it("cuts a name and a link longer than 40 characters (SHR-05), and names a page by its id without a title", async () => {
    const [name, link] = ["ő".repeat(41), `/${"a".repeat(40)}`]
    mountMenu({
      items: [
        { ...ITEMS[0], name, link },
        { ...ITEMS[3], parent_id: null, page_title: null, page_hidden: false },
      ],
    })
    const nav = await findTree()
    expect(within(nav).getByTitle(name).textContent).toBe(`${"ő".repeat(40)}…`)
    expect(within(nav).getByTitle(link).textContent).toBe(`/${"a".repeat(39)}…`)
    expect(within(nav).getByText("#5")).toBeInTheDocument()
    expect(within(nav).queryByText(page_hidden)).toBeNull()
  })

  it("says when the menu is empty", async () => {
    mountMenu({ items: [] })
    expect(await screen.findByText(tree.empty)).toBeInTheDocument()
    expect(screen.queryByRole("navigation", { name: tree.label })).toBeNull()
  })

  it("says when the tree could not be read, and reads it again on request", async () => {
    // ra-core's useDataProvider logs a rejected call outside production;
    // this test owns the console spy and accepts exactly the refusal.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    const { treeReads } = mountMenu({ failures: 1 })
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(tree.failed)
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 500 })],
    ])
    await userEvent.click(
      within(alert).getByRole("button", { name: hu.ra.action.refresh })
    )
    await findTree()
    expect(treeReads()).toBe(2)
  })
  it("moves the selected item with „Le” among the items of its menücsoport, and shows the server's tree", async () => {
    const { saves } = mountMenu({ entry: "/admin/menu_items/2" })
    const nav = await findTree()
    const down = await within(nav).findByRole("button", {
      name: hu.tree.move_down,
    })
    expect(
      within(nav).getByRole("button", { name: hu.tree.move_up })
    ).toBeDisabled()
    await userEvent.click(down)
    await waitFor(() => {
      expect(saves).toEqual([
        ["POST /api/admin/menu-items/2/move", { parentId: 1, index: 1 }],
      ])
    })
    await waitFor(() => {
      expect(itemLinks(nav).map((link) => link.textContent)).toEqual([
        "Rólunk",
        "Beiskolázás",
        "Partner",
        "Tanulóknak",
      ])
    })
    expect(
      within(nav).getByRole("button", { name: hu.tree.move_down })
    ).toBeDisabled()
  })

  it.each([
    // Partner is the first item of Rólunk: no item above it to go under.
    ["/admin/menu_items/2", "Partner", false, true],
    // Under Partner it would be a third level.
    ["/admin/menu_items/3", "Beiskolázás", false, true],
    // Rólunk is first; a menücsoport with items could go nowhere anyway.
    ["/admin/menu_items/1", "Rólunk", false, false],
    // An empty menücsoport may go into the one above it.
    ["/admin/menu_items/4", "Tanulóknak", true, false],
  ] as const)(
    "at %s offers %s „Beljebb” %s and „Kijjebb” %s within the menu's two levels",
    async (entry, _name, inEnabled, outEnabled) => {
      mountMenu({ entry })
      const nav = await findTree()
      const moveIn = await within(nav).findByRole("button", {
        name: hu.tree.move_in,
      })
      expect(moveIn.hasAttribute("disabled")).toBe(!inEnabled)
      expect(
        within(nav)
          .getByRole("button", { name: hu.tree.move_out })
          .hasAttribute("disabled")
      ).toBe(!outEnabled)
    }
  )

  it("moves an empty menücsoport into the one above it with „Beljebb”, and out after it again with „Kijjebb”", async () => {
    const { saves } = mountMenu({ entry: "/admin/menu_items/4" })
    const nav = await findTree()
    await userEvent.click(
      await within(nav).findByRole("button", { name: hu.tree.move_in })
    )
    await waitFor(() => {
      expect(saves).toEqual([
        ["POST /api/admin/menu-items/4/move", { parentId: 1, index: 2 }],
      ])
    })
    const group = within(nav).getByRole("button", { name: toggle("Rólunk") })
    const children = () =>
      document.getElementById(group.getAttribute("aria-controls") ?? "")
    await waitFor(() => {
      expect(
        within(children() as HTMLElement)
          .getAllByRole("link", { name: /^(Partner|Beiskolázás|Tanulóknak)$/ })
          .map((link) => link.textContent)
      ).toEqual(["Partner", "Beiskolázás", "Tanulóknak"])
    })
    // In Rólunk it is the last item; going in again would make a third
    // level.
    await waitFor(() => {
      expect(
        within(nav).getByRole("button", { name: hu.tree.move_in })
      ).toBeDisabled()
    })
    await userEvent.click(
      within(nav).getByRole("button", { name: hu.tree.move_out })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "POST /api/admin/menu-items/4/move",
      { parentId: null, index: 1 },
    ])
    await waitFor(() => {
      expect(itemLinks(nav).map((link) => link.textContent)).toEqual([
        "Rólunk",
        "Partner",
        "Beiskolázás",
        "Tanulóknak",
      ])
    })
    expect(
      within(children() as HTMLElement).queryByRole("link", {
        name: "Tanulóknak",
      })
    ).toBeNull()
  })
})

describe("the badges during a move", () => {
  it("shows „Üres menücsoport” by the tree on the screen, before the server answers: gone with the first item, back with the last one", async () => {
    const answers: (() => void)[] = []
    mountMenu({
      entry: "/admin/menu_items/4",
      items: ITEMS.filter((item) => item.parent_id === null),
      beforeMoveAnswer: () =>
        new Promise((resolve) => {
          answers.push(resolve)
        }),
    })
    const nav = await findTree()
    const badges = () => within(nav).queryAllByText(tree.no_children).length
    // The tree's status line, which speaks after the server's answer.
    const told = () => screen.queryByText(/^„Tanulóknak” új helye: /)
    expect(badges()).toBe(2)
    await screen.findByDisplayValue("Tanulóknak")

    // „Tanulóknak” becomes the first item of „Rólunk”: neither is empty now.
    await userEvent.click(
      await within(nav).findByRole("button", { name: hu.tree.move_in })
    )
    await waitFor(() => {
      expect(badges()).toBe(0)
    })
    await waitFor(() => {
      expect(answers).toHaveLength(1)
    })
    expect(told()).toBeNull()
    answers[0]()
    await waitFor(() => {
      expect(told()).toHaveTextContent("„Rólunk” alatt 1. a(z) 1 közül.")
    })
    expect(badges()).toBe(0)

    // And out again, the last one: both are empty menücsoportok.
    await userEvent.click(
      within(nav).getByRole("button", { name: hu.tree.move_out })
    )
    await waitFor(() => {
      expect(badges()).toBe(2)
    })
    await waitFor(() => {
      expect(answers).toHaveLength(2)
    })
    answers[1]()
    await waitFor(() => {
      expect(told()).toHaveTextContent("2. a(z) 2 közül.")
    })
    expect(badges()).toBe(2)
  })
})

describe("the menücsoport in the open item's form", () => {
  const { fields, top_level } = hu.resources.menu_items

  /** The menücsoport that the open form names. */
  const shownParent = () => {
    const row = screen.getByText(fields.parent_id, { selector: "dt" })
    return within(row.parentElement as HTMLElement).getAllByRole(
      "definition"
    )[0]
  }

  /** The name input of the open form, once it is there. */
  const nameInput = () => screen.findByRole("textbox", { name: /^Név/ })

  /** The tree's status line, which speaks after the server's answer. */
  const told = () => screen.queryByText(/ új helye: /)

  /**
   * Holds back the answers to the moves.
   *
   * @returns what each move's answer waits for, and `answer`, which lets the
   *   only held one go once it was asked for.
   */
  const heldMoves = () => {
    const held: (() => void)[] = []
    return {
      beforeMoveAnswer: () =>
        new Promise<void>((resolve) => {
          held.push(resolve)
        }),
      answer: async () => {
        await waitFor(() => {
          expect(held).toHaveLength(1)
        })
        held.pop()?.()
      },
    }
  }

  it.each([
    {
      what: "out of its menücsoport",
      id: 2,
      name: "Partner",
      button: hu.tree.move_out,
      from: "Rólunk",
      to: top_level,
    },
    {
      what: "into a menücsoport",
      id: 4,
      name: "Tanulóknak",
      button: hu.tree.move_in,
      from: top_level,
      to: "Rólunk",
    },
  ])(
    "follows a move $what at once and after the answer, and leaves alone what is typed, the focus and the version of the next save",
    async ({ id, name, button, from, to }) => {
      const { beforeMoveAnswer, answer } = heldMoves()
      const { saves, itemReads, treeReads } = mountMenu({ beforeMoveAnswer })
      const nav = await findTree()
      await userEvent.click(within(nav).getByRole("link", { name }))
      const input = await nameInput()
      expect(shownParent()).toHaveTextContent(from)
      // The form shows the tree that the screen has read, and reads none.
      expect(treeReads()).toBe(1)
      await userEvent.type(input, " ma")

      await userEvent.click(
        await within(nav).findByRole("button", { name: button })
      )
      await waitFor(() => {
        expect(shownParent()).toHaveTextContent(to)
      })
      // The server has not answered yet, and the editor types on.
      expect(told()).toBeNull()
      await userEvent.type(input, " is")
      await answer()
      await waitFor(() => {
        expect(told()).not.toBeNull()
      })
      expect(shownParent()).toHaveTextContent(to)
      expect(await nameInput()).toBe(input)
      expect(input).toHaveFocus()
      expect(input).toHaveValue(`${name} ma is`)
      expect(itemReads).toEqual([id])

      // The save is based on the version that the form was filled with.
      await userEvent.click(
        screen.getByRole("button", { name: hu.app.form.save_and_edit })
      )
      await waitFor(() => {
        expect(saves).toHaveLength(2)
      })
      expect(saves[1]).toEqual([
        `PUT /api/admin/menu-items/${String(id)}`,
        expect.objectContaining({
          name: `${name} ma is`,
          version: BASE.version,
        }),
      ])
      expect(saves[1][1]).not.toHaveProperty("overwrite")
      expect(await within(nav).findByText(`${name} ma is`)).toBeInTheDocument()
      expect(shownParent()).toHaveTextContent(to)
      expect(screen.queryByTestId("stale-save")).toBeNull()
    }
  )

  it("goes back to the old one when the server refuses the move, and keeps what is typed", async () => {
    // ra-core's useDataProvider logs a rejected call outside production;
    // this test owns the console spy and accepts exactly the refusal.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    const { beforeMoveAnswer, answer } = heldMoves()
    const { itemReads } = mountMenu({
      entry: "/admin/menu_items/4",
      beforeMoveAnswer,
      refuseMove: refusal(422, "field_unavailable_record", "parentId"),
    })
    const nav = await findTree()
    const input = await nameInput()
    await userEvent.type(input, " ma")
    await userEvent.click(
      await within(nav).findByRole("button", { name: hu.tree.move_in })
    )
    await waitFor(() => {
      expect(shownParent()).toHaveTextContent("Rólunk")
    })
    await userEvent.click(input)
    await answer()
    await waitFor(() => {
      expect(shownParent()).toHaveTextContent(top_level)
    })
    expect(input).toBeInTheDocument()
    expect(input).toHaveFocus()
    expect(input).toHaveValue("Tanulóknak ma")
    expect(itemReads).toEqual([4])
    expect(
      await screen.findByText(hu.errors.field_unavailable_record)
    ).toBeInTheDocument()
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 422 })],
    ])
  })

  it("stays, with what is typed, when other items move or get another name", async () => {
    const { stored, treeReads } = mountMenu({ entry: "/admin/menu_items/2" })
    const nav = await findTree()
    const input = await nameInput()
    await userEvent.type(input, " ma")

    // Another person puts „Beiskolázás” before „Partner”, and renames the
    // other menücsoport; the window that gets the focus back reads both.
    for (const changed of [
      { id: 3, position: 0 },
      { id: 2, position: 1 },
      { id: 4, name: "Diákoknak" },
    ]) {
      const at = stored.findIndex(({ id }) => id === changed.id)
      stored[at] = { ...stored[at], ...changed }
    }
    act(() => {
      window.dispatchEvent(new Event("visibilitychange"))
    })
    await waitFor(() => {
      expect(itemLinks(nav).map((link) => link.textContent)).toEqual([
        "Rólunk",
        "Beiskolázás",
        "Partner",
        "Diákoknak",
      ])
    })
    expect(treeReads()).toBe(2)
    expect(shownParent()).toHaveTextContent("Rólunk")
    expect(await nameInput()).toBe(input)
    expect(input).toHaveFocus()
    expect(input).toHaveValue("Partner ma")
  })
})

describe("the „Információk menü” trash", () => {
  /** Hírek, a top-level item in the trash. */
  const HIREK: MenuItemResponse = {
    ...BASE,
    id: 6,
    name: "Hírek",
    kind: "internal_link",
    link: "/hirek",
    position: 2,
    deleted: DELETION,
  }

  /** Pályázatok, an item of Rólunk in the trash, which links a page. */
  const PALYAZATOK: MenuItemResponse = {
    ...BASE,
    id: 7,
    name: "Pályázatok",
    kind: "page_link",
    page_id: 8,
    page_title: "Elnyert pályázatok",
    parent_id: 1,
    parent_name: "Rólunk",
    position: 2,
    deleted: DELETION,
  }

  /**
   * The rows of the trash's table, without its header.
   *
   * @returns each row's cells' texts.
   */
  const trashRows = async () => {
    const table = await screen.findByRole("table")
    return within(table)
      .getAllByRole("row")
      .slice(1)
      .map((row) =>
        within(row)
          .getAllByRole("cell")
          .map((cell) => cell.textContent)
      )
  }

  it("offers „Lomtár” to an account that may restore, and lists the items in the trash in place of the tree", async () => {
    const { router } = mountMenu({ trashed: [PALYAZATOK, HIREK] })
    await findTree()
    await userEvent.click(
      await screen.findByRole("link", { name: hu.trash.name })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/menu_items/trash")
    })
    const rows = await trashRows()
    expect(rows).toHaveLength(2)
    // Where an item leads is a page's title or a link, so its column is
    // „Hová mutat”, not „Link”.
    const fields = hu.resources.menu_items.fields
    const table = within(screen.getByRole("table"))
    for (const name of [
      fields.name,
      fields.parent_name,
      fields.kind,
      fields.target,
    ]) {
      expect(table.getByRole("columnheader", { name })).toBeInTheDocument()
    }
    expect(table.queryByRole("columnheader", { name: fields.link })).toBeNull()
    // The name, the menücsoport (the top level for none), the kind, where
    // it leads, and when and by whom it was deleted.
    expect(rows[0]).toEqual(
      expect.arrayContaining([
        "Pályázatok",
        "Rólunk",
        hu.enums.menu_item_kind.page_link,
        "Elnyert pályázatok",
        "Próba Adminisztrátor",
      ])
    )
    expect(rows[1]).toEqual(
      expect.arrayContaining([
        "Hírek",
        TOP_LEVEL,
        hu.enums.menu_item_kind.internal_link,
        "/hirek",
      ])
    )
    expect(screen.queryByRole("navigation", { name: tree.label })).toBeNull()
    expect(
      await screen.findAllByRole("button", { name: hu.trash.restore.action })
    ).toHaveLength(2)
    // The permanent delete is the admin role's (ADR 0011 §6).
    expect(
      screen.queryByRole("button", { name: hu.trash.purge.action })
    ).toBeNull()
  })

  it("offers no „Lomtár” to an account that may not restore", async () => {
    mountMenu({ actions: ["list", "show", "create", "edit", "history"] })
    await findTree()
    await screen.findByRole("link", { name: tree.new_top_level })
    expect(screen.queryByRole("link", { name: hu.trash.name })).toBeNull()
  })

  it("restores an item, which the tree shows last in its menücsoport on the way back", async () => {
    const { saves } = mountMenu({
      entry: "/admin/menu_items/trash",
      trashed: [PALYAZATOK],
    })
    await trashRows()
    await userEvent.click(
      await screen.findByRole("button", { name: hu.trash.restore.action })
    )
    await waitFor(() => {
      expect(saves).toContainEqual([
        "POST /api/admin/menu-items/7/restore",
        null,
      ])
    })
    expect(
      await screen.findByText(
        hu.trash.restore.done.replace("%{name}", "Pályázatok")
      )
    ).toBeInTheDocument()
    await userEvent.click(screen.getByRole("link", { name: tree.back }))
    const nav = await findTree()
    await waitFor(() => {
      expect(itemLinks(nav).map((link) => link.textContent)).toEqual([
        "Rólunk",
        "Partner",
        "Beiskolázás",
        "Pályázatok",
        "Tanulóknak",
      ])
    })
  })

  it("moves an item to the trash from its form, back to the tree without it", async () => {
    const { router, saves, treeReads } = mountMenu({
      entry: "/admin/menu_items/4",
    })
    const nav = await findTree()
    await screen.findByDisplayValue("Tanulóknak")
    const before = treeReads()
    await userEvent.click(
      await screen.findByRole("button", { name: hu.ra.action.delete })
    )
    const dialog = within(await screen.findByRole("dialog"))
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/menu_items")
    })
    expect(saves).toContainEqual(["DELETE /api/admin/menu-items/4", null])
    // The tree is read again: the server closed the gap that the item left.
    await waitFor(() => {
      expect(treeReads()).toBeGreaterThan(before)
    })
    await waitFor(() => {
      expect(itemLinks(nav).map((link) => link.textContent)).toEqual([
        "Rólunk",
        "Partner",
        "Beiskolázás",
      ])
    })
  })

  it("says that a menücsoport with items cannot go to the trash, and names them", async () => {
    // ra-core logs the refused delete, which the test setup would fail the
    // test for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { router } = mountMenu({ entry: "/admin/menu_items/1" })
    await findTree()
    await screen.findByDisplayValue("Rólunk")
    await userEvent.click(
      await screen.findByRole("button", { name: hu.ra.action.delete })
    )
    const dialog = within(await screen.findByRole("dialog"))
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    expect(
      await screen.findByText(
        hu.errors["menu.has_children"]
          .replace("%{count}", "2")
          .replace("%{items}", "„Partner”, „Beiskolázás”"),
        { exact: false }
      )
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/menu_items/1")
  })
})
