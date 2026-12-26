/**
 * The menu item forms (parity MENU-01, MENU-02; SHR-07, SHR-09, SHR-18; ADR
 * 0018 §3) in the whole admin over one `fetch` stub: the fields of each
 * kind, what each save sends, the page picker and the tree's parent picker
 * (`src/components/tree/TreeParentInput.tsx`), which offers the top level
 * and the menücsoportok and disables the items below them, the menücsoport
 * that an edit does not change, the history with its kinds named in
 * Hungarian and a revert that fills the page picker, the refusals at their
 * inputs, and a save refused for a newer version. What every resource form
 * shares is tested with the labels (`labels/LabelForm.test.tsx`); the picker
 * itself in `RecordPicker.test.tsx`. The rules are the server's
 * (`tests/requests/admin_menu_items_write.rs`, and `e2e/menu-items.spec.ts`
 * against backend3).
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { MenuItemKind } from "@/bindings/MenuItemKind"
import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import type { PageResponse } from "@/bindings/PageResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"
import { held } from "@/test/saved-form"

/** An invented page link in a menücsoport. */
const ITEM: MenuItemResponse = {
  id: 7,
  name: "Iskolatörténet",
  kind: "page_link",
  page_id: 4,
  page_title: "Az iskola története",
  page_hidden: false,
  link: null,
  parent_id: 1,
  parent_name: "Rólunk",
  position: 2,
  version: "2026-12-10T08:00:00.000001Z",
  updated_at: "2026-12-10T08:00:00.000001Z",
}

/** An invented menücsoport, the only top-level item. */
const GROUP: MenuItemResponse = {
  ...ITEM,
  id: 1,
  name: "Rólunk",
  kind: "internal_link",
  page_id: null,
  page_title: null,
  link: "/rolunk",
  parent_id: null,
  parent_name: null,
  position: 0,
}

/** An invented page, which the page picker offers. */
const PAGE: PageResponse = {
  id: 4,
  title: "Az iskola története",
  slug: "tortenet",
  internal_note: null,
  seo_description: null,
  published: true,
  public_url: "http://localhost:5150/information/tortenet",
  version: "2026-12-01T08:00:00Z",
  updated_at: "2026-12-01T08:00:00Z",
  has_menu_item: false,
}

/**
 * An invented account with `edit menu`, which also reads the pages: the
 * server's access map for it, with the trash's delete and restore and
 * without the purge, which is the `admin` role's (ADR 0011 §6).
 */
const ME: MeResponse = {
  pid: "6b1d3f75-8c2e-4a90-b4d6-1e3f5a7c9b02",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit menu"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    menu_items: [
      "list",
      "show",
      "create",
      "edit",
      "delete",
      "restore",
      "history",
    ],
    pages: ["list", "show"],
  },
}

/** The two revisions of item 7, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-10T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of item 7's revisions: it was created as a page link to
 * {@link PAGE}, then turned into the internal link of {@link GROUP}, which
 * the history test stores.
 */
const REVISION_FIELDS: Readonly<Record<string, RevisionFieldsResponse>> = {
  "/menu-items/7/revisions/1": {
    revision_no: 1,
    fields: [
      { name: "name", value: "Iskolatörténet", purged_ids: [] },
      { name: "kind", value: "page_link", purged_ids: [] },
      { name: "page_id", value: PAGE.id, purged_ids: [] },
      { name: "link", value: null, purged_ids: [] },
    ],
  },
  "/menu-items/7/revisions/2": {
    revision_no: 2,
    fields: [
      { name: "name", value: GROUP.name, purged_ids: [] },
      { name: "kind", value: "internal_link", purged_ids: [] },
      { name: "page_id", value: null, purged_ids: [] },
      { name: "link", value: GROUP.link, purged_ids: [] },
    ],
  },
}

const { save_and_back, save_and_edit, picker } = hu.app.form
const { help, fields, top_level } = hu.resources.menu_items

/**
 * Mounts the admin at `entry` over a stub that answers `item` to every read
 * and save of an item.
 *
 * @param entry - the initial path.
 * @param options - `item`: the stored item, {@link ITEM} by default;
 *   `refuse`: the answer to the first save, if it is refused; `release`:
 *   what that answer waits for, nothing by default; `tree`: the items of the
 *   tree beside the form, which the parent picker offers, none by default, so
 *   that every name a test looks for is the form's.
 * @returns the memory router, the saves received so far, each as its method
 *   and path and its body, parsed, and the queries of the two lists.
 */
function mount(
  entry: string,
  {
    item = ITEM,
    refuse,
    release,
    tree = [],
  }: {
    item?: MenuItemResponse
    refuse?: () => Response
    release?: Promise<void>
    tree?: readonly MenuItemResponse[]
  } = {}
) {
  const saves: [string, unknown][] = []
  const lists: string[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      saves.push([`${method} ${path}`, JSON.parse(String(init?.body))])
      if (isFirst && refuse !== undefined) {
        await release
        return refuse()
      }
      return Response.json(item, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(ME)
      case "/menu-items/7":
        return Response.json(item)
      // The tree beside the form and in the parent picker
      // (`MenuTree.test.tsx` tests the tree).
      case "/menu-items/tree":
        return Response.json({ data: tree, total: tree.length })
      case "/menu-items":
      case "/pages": {
        lists.push(`${path}${url.search}`)
        // getMany asks by id; the pickers' popups by the list's filters.
        const rows = path === "/pages" ? [PAGE] : [GROUP]
        return Response.json({ data: rows, total: rows.length })
      }
      // The history panel's reads, once it is opened.
      case "/menu-items/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/menu-items/7/revisions/1":
      case "/menu-items/7/revisions/2":
        return Response.json(REVISION_FIELDS[path])
      case "/menu-items/7/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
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
  return { router, saves, lists }
}

/** The name input, once the form is on screen. */
const nameInput = () => screen.findByRole("textbox", { name: /^Név/ })

/** The link input. */
const linkInput = () => screen.getByRole("textbox", { name: /^Link/ })

/**
 * The radio button of a kind.
 *
 * @param name - its label.
 * @returns the button.
 */
const kindButton = (name: string) => screen.getByRole("radio", { name })

/**
 * The button of a picker.
 *
 * @param label - the field's label.
 * @param action - what the button says.
 * @returns the button.
 */
const pickerButton = (label: string, action: string) =>
  screen.getByRole("button", { name: `${label} ${action}` })

/**
 * Chooses a record in a picker's popup.
 *
 * @param label - the field's label.
 * @param name - the record's name.
 */
async function pick(label: string, name: string): Promise<void> {
  await userEvent.click(pickerButton(label, picker.choose))
  await userEvent.click(await screen.findByRole("option", { name }))
}

/**
 * The parent picker, once it shows the tree.
 *
 * @returns its radio group.
 */
const parentPicker = () =>
  screen.findByRole("radiogroup", { name: fields.parent_id })

/** The menü as the tree beside the form shows it: a menücsoport and its item. */
const MENU = [GROUP, ITEM] as const

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("creating a menu item", () => {
  it("starts as a page link without a page or menücsoport, and refuses an empty name without a request", async () => {
    const { saves } = mount("/admin/menu_items/create", { tree: MENU })
    expect(
      await screen.findByRole("heading", { name: "Menüpont létrehozása" })
    ).toBeInTheDocument()
    expect(await nameInput()).toBeRequired()
    expect(await nameInput()).toHaveAccessibleDescription(help.name)
    expect(kindButton(hu.enums.menu_item_kind.page_link)).toBeChecked()
    // The kit writes no label over radio buttons on its own.
    expect(screen.getByRole("radiogroup", { name: fields.kind })).toBeRequired()
    expect(screen.getByText(fields.kind)).toHaveTextContent(/\*$/)
    // The page picker's marker is hidden from screen readers, so its help
    // text says that it is required.
    expect(
      pickerButton(fields.page_id, picker.choose)
    ).toHaveAccessibleDescription(help.page_id)
    const parents = await parentPicker()
    expect(parents).toHaveAccessibleDescription(help.parent_id)
    expect(
      within(parents).getByRole("radio", { name: top_level })
    ).toBeChecked()
    expect(screen.queryByRole("textbox", { name: /^Link/ })).toBeNull()
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      1
    )
    expect(saves).toEqual([])
  })

  it("sends a page link with the page chosen by its title and the menücsoport chosen in the tree, where only top-level items may take an item", async () => {
    const { router, saves, lists } = mount("/admin/menu_items/create", {
      tree: MENU,
    })
    await userEvent.type(await nameInput(), " Iskolatörténet ")
    await pick(fields.page_id, PAGE.title)
    const parents = await parentPicker()
    // An item of a menücsoport would make a third level (ADR 0018 §3.2).
    const below = within(parents).getByRole("radio", { name: ITEM.name })
    expect(below).toHaveAttribute("aria-disabled", "true")
    expect(below.closest("[title]")).toHaveAttribute(
      "title",
      hu.tree.parent_over_cap
    )
    await userEvent.click(
      within(parents).getByRole("radio", { name: GROUP.name })
    )
    expect(
      within(parents).getByRole("radio", { name: GROUP.name })
    ).toBeChecked()
    // The pages sort by their title; the parents are the tree's, which no
    // list of the menu items is read for.
    expect(lists).toContain("/pages?page=1&perPage=10&sort=title&order=ASC")
    expect(lists.filter((query) => query.startsWith("/menu-items"))).toEqual([])
    // The save makes ra-core read the menu items' queries again, and react-query
    // cancels such a read that is still open. ra-core logs a rejected call
    // outside production unless it is an `AbortError` that is `instanceof
    // DOMException`; under jsdom the abort's reason comes from another realm
    // than the global `DOMException`, so ra-core logs it here, as a browser
    // never does (`src/data-provider/abort-signal.test.tsx`). This test owns
    // the console spy and accepts exactly that.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/menu_items")
    })
    for (const call of consoleError.mock.calls) {
      expect(call).toEqual([expect.objectContaining({ name: "AbortError" })])
    }
    expect(saves[0]).toEqual([
      "POST /menu-items",
      {
        name: " Iskolatörténet ",
        kind: "page_link",
        page_id: PAGE.id,
        link: null,
        parent_id: GROUP.id,
      },
    ])
  })

  it("sends a link of either kind, with its own help text, and no page that the form still holds", async () => {
    const { saves } = mount("/admin/menu_items/create")
    await userEvent.type(await nameInput(), "Hírek")
    await pick(fields.page_id, PAGE.title)
    await userEvent.click(kindButton(hu.enums.menu_item_kind.internal_link))
    expect(linkInput()).toBeRequired()
    expect(linkInput()).toHaveAccessibleDescription(help.internal_link)
    expect(
      screen.queryByRole("button", { name: new RegExp(`^${fields.page_id} `) })
    ).toBeNull()
    await userEvent.type(linkInput(), "/hirek")
    await userEvent.click(kindButton(hu.enums.menu_item_kind.external_link))
    // The typed link stays when the kind changes.
    expect(linkInput()).toHaveValue("/hirek")
    expect(linkInput()).toHaveAccessibleDescription(help.external_link)
    await userEvent.clear(linkInput())
    await userEvent.type(linkInput(), "https://example.org/")
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "POST /menu-items",
          {
            name: "Hírek",
            kind: "external_link",
            page_id: null,
            link: "https://example.org/",
            parent_id: null,
          },
        ],
      ])
    })
  })

  it("opened from a menücsoport's „Új menüpont ide” button, has it chosen, and sends the top level once that is chosen", async () => {
    const { saves } = mount(
      `/admin/menu_items/create?${new URLSearchParams({
        source: JSON.stringify({ parent_id: GROUP.id }),
      })}`,
      { tree: MENU }
    )
    await userEvent.type(await nameInput(), "Hírek")
    await userEvent.click(kindButton(hu.enums.menu_item_kind.internal_link))
    await userEvent.type(linkInput(), "/hirek")
    const parents = await parentPicker()
    await waitFor(() => {
      expect(
        within(parents).getByRole("radio", { name: GROUP.name })
      ).toBeChecked()
    })
    await userEvent.click(
      within(parents).getByRole("radio", { name: top_level })
    )
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "POST /menu-items",
          expect.objectContaining({ name: "Hírek", parent_id: null }),
        ],
      ])
    })
  })

  it("refuses an empty link without a request", async () => {
    const { saves } = mount("/admin/menu_items/create")
    await userEvent.type(await nameInput(), "Hírek")
    await userEvent.click(kindButton(hu.enums.menu_item_kind.internal_link))
    await click(save_and_back)
    await waitFor(() => {
      expect(linkInput()).toHaveAccessibleDescription(
        expect.stringContaining(hu.ra.validation.required)
      )
    })
    expect(saves).toEqual([])
  })
})

describe("editing a menu item", () => {
  it("shows the stored fields and the menücsoport without an input, and sends no parent", async () => {
    const { saves } = mount("/admin/menu_items/7")
    expect(await nameInput()).toHaveValue(ITEM.name)
    expect(
      await screen.findByRole("heading", {
        name: "Menüpont szerkesztése: Iskolatörténet",
      })
    ).toBeInTheDocument()
    expect(kindButton(hu.enums.menu_item_kind.page_link)).toBeChecked()
    await waitFor(() => {
      expect(screen.getByText(PAGE.title)).toBeInTheDocument()
    })
    const place = screen.getByText(fields.parent_id).closest("dl")
    expect(place).toHaveTextContent(`${fields.parent_id}Rólunk`)
    expect(
      within(place as HTMLElement).getByText(help.parent_fixed)
    ).toBeVisible()
    expect(
      screen.queryByRole("button", {
        name: new RegExp(`^${fields.parent_id} `),
      })
    ).toBeNull()
    // „Törlés” for an account that may delete; `MenuTree.test.tsx` takes
    // the delete itself through its question.
    expect(
      await screen.findByRole("button", { name: hu.ra.action.delete })
    ).toBeVisible()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /menu-items/7",
          {
            name: ITEM.name,
            kind: "page_link",
            page_id: ITEM.page_id,
            link: null,
            version: ITEM.version,
          },
        ],
      ])
    })
  })

  it("says „Felső szint” for a top-level item, and turns it into another kind", async () => {
    const { saves } = mount("/admin/menu_items/7", {
      item: { ...GROUP, id: 7 },
    })
    expect(await nameInput()).toHaveValue(GROUP.name)
    expect(screen.getByText(fields.parent_id).closest("dl")).toHaveTextContent(
      top_level
    )
    expect(linkInput()).toHaveValue(GROUP.link)
    await userEvent.click(kindButton(hu.enums.menu_item_kind.page_link))
    await pick(fields.page_id, PAGE.title)
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /menu-items/7",
          {
            name: GROUP.name,
            kind: "page_link",
            page_id: PAGE.id,
            link: null,
            version: GROUP.version,
          },
        ],
      ])
    })
  })
})

describe("a menu item's history", () => {
  it("names the kinds in Hungarian, fills the page picker from a revision, and saves a revert", async () => {
    const { saves } = mount("/admin/menu_items/7", {
      item: { ...GROUP, id: 7 },
    })
    expect(await nameInput()).toHaveValue(GROUP.name)
    await click(hu.history.title)
    const { compare } = hu.history
    const { menu_item_kind } = hu.enums
    await waitFor(() => {
      const rows = within(
        screen.getByRole("table", { name: compare.title })
      ).getAllByRole("row")
      expect(
        rows.map((row) =>
          [...row.querySelectorAll("th, td")].map((cell) => cell.textContent)
        )
      ).toEqual([
        ["Mező", "Előtte: 1. változat", "Utána: 2. változat"],
        [`${fields.name}${compare.changed}`, "Iskolatörténet", GROUP.name],
        [
          `${fields.kind}${compare.changed}`,
          menu_item_kind.page_link,
          menu_item_kind.internal_link,
        ],
        [`${fields.page_id}${compare.changed}`, String(PAGE.id), compare.empty],
        [`${fields.link}${compare.changed}`, compare.empty, GROUP.link],
      ])
    })
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Iskolatörténet")
    })
    expect(kindButton(menu_item_kind.page_link)).toBeChecked()
    // The page picker comes back with the revision's page, read by its id.
    await waitFor(() => {
      expect(screen.getByText(PAGE.title)).toBeInTheDocument()
    })
    expect(screen.queryByRole("textbox", { name: /^Link/ })).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /menu-items/7",
          {
            name: "Iskolatörténet",
            kind: "page_link",
            page_id: PAGE.id,
            link: null,
            revert_of: 1,
            version: GROUP.version,
          },
        ],
      ])
    })
  })
})

describe("a refused menu item", () => {
  it.each([
    [
      "an internal link of another form",
      refusal(422, "menu.internal_link_invalid", "link"),
      hu.errors["menu.internal_link_invalid"],
    ],
    [
      "an external link of another form",
      refusal(422, "menu.external_link_invalid", "link"),
      hu.errors["menu.external_link_invalid"],
    ],
    [
      "a link that is too long",
      refusal(422, "field_too_long", "link", { max: 255 }),
      "Legfeljebb 255 karakter lehet.",
    ],
  ])("shows %s at the link", async (_what, refuse, message) => {
    const { router, saves } = mount("/admin/menu_items/create", { refuse })
    await userEvent.type(await nameInput(), "Hírek")
    await userEvent.click(kindButton(hu.enums.menu_item_kind.internal_link))
    await userEvent.type(linkInput(), "hirek")
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(() => {
      expect(linkInput()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(router.state.location.pathname).toBe("/admin/menu_items/create")
    expect(saves).toHaveLength(1)
  })

  it("shows a page in the trash at its picker", async () => {
    const { saves } = mount("/admin/menu_items/create", {
      refuse: refusal(422, "field_unavailable_record", "page_id"),
    })
    await userEvent.type(await nameInput(), "Iskolatörténet")
    await pick(fields.page_id, PAGE.title)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(() => {
      expect(
        screen.getByRole("button", {
          name: `${fields.page_id} ${picker.replace}`,
        })
      ).toHaveAccessibleDescription(
        expect.stringContaining(hu.errors.field_unavailable_record)
      )
    })
    expect(saves).toHaveLength(1)
  })

  it.each([
    [
      "a menücsoport that went below the top level meanwhile",
      refusal(422, "menu.max_depth", "parent_id"),
      hu.errors["menu.max_depth"],
    ],
    [
      "a menücsoport in the trash",
      refusal(422, "field_unavailable_record", "parent_id"),
      hu.errors.field_unavailable_record,
    ],
  ])("shows %s at the parent picker", async (_what, refuse, message) => {
    const { saves } = mount("/admin/menu_items/create", { refuse, tree: MENU })
    await userEvent.type(await nameInput(), "Iskolatörténet")
    await pick(fields.page_id, PAGE.title)
    await userEvent.click(
      within(await parentPicker()).getByRole("radio", { name: GROUP.name })
    )
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await parentPicker()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(saves).toHaveLength(1)
  })

  /** An item whose link is no path of the site, but another site's address. */
  const MISNAMED: MenuItemResponse = {
    ...GROUP,
    id: 7,
    link: "https://example.org/",
  }

  /**
   * Saves item 7, clicks kinds while the save is under way, and lets it be
   * refused then.
   *
   * @param item - the stored item.
   * @param refuse - the refusal.
   * @param kinds - the kinds that are clicked, one after another.
   * @returns the saves, as {@link mount} has them.
   */
  async function refuseAfterKinds(
    item: MenuItemResponse,
    refuse: () => Response,
    ...kinds: readonly MenuItemKind[]
  ) {
    const { promise: release, letGo } = held<void>()
    const { saves } = mount("/admin/menu_items/7", { item, refuse, release })
    await nameInput()
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    for (const kind of kinds) {
      await userEvent.click(kindButton(hu.enums.menu_item_kind[kind]))
    }
    letGo()
    return saves
  }

  it.each([
    [
      "a link, whose input is gone",
      MISNAMED,
      "menu.internal_link_invalid",
      "link",
      "page_link",
    ],
    [
      "a link that is right for the new kind",
      MISNAMED,
      "menu.internal_link_invalid",
      "link",
      "external_link",
    ],
    [
      "a page, whose picker is gone",
      ITEM,
      "field_unavailable_record",
      "page_id",
      "internal_link",
    ],
  ] as const)(
    "tells in a notice of %s, when the kind was changed during the save",
    async (_what, item, code, field, kind) => {
      const saves = await refuseAfterKinds(
        item,
        refusal(422, code, field),
        kind
      )
      expect(
        await screen.findByText(
          `A mentés nem sikerült. ${fields[field]}: ${hu.errors[code]} Ha közben már javítottad, mentsd el újra!`
        )
      ).toBeVisible()
      expect(document.querySelector('[aria-invalid="true"]')).toBeNull()
      expect(screen.queryByText(hu.ra.message.invalid_form)).toBeNull()
      if (kind === "external_link") {
        await click(save_and_edit)
        await waitFor(() => {
          expect(saves).toHaveLength(2)
        })
        expect(saves[1]?.[1]).toMatchObject({ kind, link: MISNAMED.link })
      }
    }
  )

  it("shows a refused link at its input when the kind is the refused one again", async () => {
    await refuseAfterKinds(
      MISNAMED,
      refusal(422, "menu.internal_link_invalid", "link"),
      "page_link",
      "internal_link"
    )
    await waitFor(() => {
      expect(linkInput()).toHaveAccessibleDescription(
        `${help.internal_link} ${hu.errors["menu.internal_link_invalid"]}`
      )
    })
    expect(linkInput()).toHaveAttribute("aria-invalid", "true")
    expect(screen.queryByText(/^A mentés nem sikerült\./)).toBeNull()
  })

  it("keeps what was typed when the item was saved elsewhere meanwhile, and saves it on purpose (ADR 0064)", async () => {
    const { saves } = mount("/admin/menu_items/7", {
      refuse: refusal(409, "record_changed"),
    })
    const name = await nameInput()
    await userEvent.clear(name)
    await userEvent.type(name, "Történet")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(await nameInput()).toHaveValue("Történet")
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "PUT /menu-items/7",
      expect.objectContaining({
        name: "Történet",
        version: ITEM.version,
        overwrite: true,
      }),
    ])
  })
})
