/**
 * The page forms (parity PAGE-01, PAGE-02; SHR-07, SHR-09, SHR-18; ADR 0018
 * §2, ADR 0073) in the whole admin over one `fetch` stub: the fields, what
 * each save sends, the warning of a published page's moved slug,
 * „Megnyitás a honlapon”, the refusals at their inputs, a save refused for a
 * newer version, the history with a revert that keeps „Közzétéve”, and the
 * body on the „Tartalom” tab (EDIT-01): its read, what a save sends of it, a
 * refused or unreadable body and a revision's body. What every resource form
 * shares is tested with the labels (`labels/LabelForm.test.tsx`,
 * `history/`), and the body's finer cases, which `RecordBody.tsx` shares,
 * with the posts (`posts/PostForm.test.tsx`). The rules are the server's
 * (`tests/requests/admin_pages_write.rs`, `admin_pages_content.rs`, and
 * `e2e/page-forms.spec.ts` and `e2e/page-body.spec.ts` against backend3).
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
import type { PageResponse } from "@/bindings/PageResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { refusal } from "@/test/labels-admin"

import { movesSlug } from "./PageForm"
import { answeredMenuItems, hidesPage } from "./PageHideWarning"

/** An invented published page with every field. */
const PAGE: PageResponse = {
  id: 7,
  title: "Menza",
  slug: "menza",
  internal_note: "A régi „Étkezés” helyett",
  seo_description: "A menza nyitvatartása és az ebédbefizetés.",
  published: true,
  public_url: "http://localhost:5150/information/menza",
  version: "2026-12-10T08:00:00.000001Z",
  updated_at: "2026-12-10T08:00:00.000001Z",
  has_menu_item: true,
}

/**
 * The live menu items that link {@link PAGE}, as the server reads them, with
 * none under them.
 */
const MENU_ITEMS = {
  count: 2,
  items: "„Menza”, „Ebéd”",
  under_count: 0,
  under_items: "",
}

/** An invented account with every page action that this slice offers. */
const ME: MeResponse = {
  pid: "8a4c2e10-6b3d-4f57-9e81-0d2c4b6a8f13",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit pages"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { pages: ["list", "show", "create", "edit", "history"] },
}

/** The page's two revisions, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-10T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  actor: { kind: "user", name: ME.name, active: true },
}))

/** The page's stored body, as its body route serves it at first. */
const STORED_BODY = "<p>A menza hétköznap 12-től 15 óráig van nyitva.</p>"

/**
 * The fields of revision 1: a hidden page with another title and slug, and
 * the stored body as its display copy, so that loading it changes no body.
 */
const REVISION_FIELDS: RevisionFieldsResponse = {
  revision_no: 1,
  fields: [
    { name: "title", value: "Étkezés", purged_ids: [] },
    { name: "slug", value: "etkezes", purged_ids: [] },
    { name: "internal_note", value: null, purged_ids: [] },
    { name: "seo_description", value: null, purged_ids: [] },
    { name: "published", value: false, purged_ids: [] },
    { name: "content", value: STORED_BODY, purged_ids: [] },
  ],
}

const { save_and_back, save_and_edit } = hu.app.form
const {
  help,
  slug_change_warning,
  open_on_site,
  open_on_site_hidden,
  hide_warning,
  hide_warning_failed,
  hide_warning_under,
} = hu.resources.pages

/**
 * Mounts the admin at `entry` over a stub that answers `page` to every read
 * and save of a page.
 *
 * @param entry - the initial path.
 * @param options - `page`: the stored page, {@link PAGE} by default, or a
 *   function that gives it at each answer; `refuse`: the answer to the
 *   first save, if it is refused; `menuItems`: the answer to a read of the
 *   page's menu items, {@link MENU_ITEMS} by default; `me`: the signed-in
 *   account, {@link ME} by default; `body`: the answer to a read of the
 *   page's body, given the stored body, by default its `ContentResponse`.
 *   The stored body starts as {@link STORED_BODY}, and a save that sends a
 *   body stores it; `revision`: the fields of both revisions,
 *   {@link REVISION_FIELDS} by default.
 * @returns the memory router, the saves received so far, each as its
 *   method and path and its body, parsed, the paths read so far, a function
 *   that counts the reads of the page's menu items so far, and the query
 *   client that ra-core caches its answers in.
 */
function mount(
  entry: string,
  {
    page = PAGE,
    refuse,
    menuItems = () => Response.json(MENU_ITEMS),
    me = ME,
    body = (content) => Response.json({ content }),
    revision = REVISION_FIELDS,
  }: {
    page?: PageResponse | (() => PageResponse)
    refuse?: () => Response
    menuItems?: () => Response
    me?: MeResponse
    body?: (stored: string) => Response | Promise<Response>
    revision?: RevisionFieldsResponse
  } = {}
) {
  const saves: [string, unknown][] = []
  const reads: string[] = []
  const current = () => (typeof page === "function" ? page() : page)
  let storedBody = STORED_BODY
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      const sent: unknown = JSON.parse(String(init?.body))
      saves.push([`${method} ${path}`, sent])
      if (isFirst && refuse !== undefined) {
        return refuse()
      }
      const { content } = (sent ?? {}) as { content?: unknown }
      if (typeof content === "string") {
        storedBody = content
      }
      return Response.json(current(), {
        status: method === "POST" ? 201 : 200,
      })
    }
    reads.push(path)
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/pages/7/menu-items":
        return menuItems()
      case "/pages":
        return Response.json({ data: [current()], total: 1 })
      case "/pages/7":
        return Response.json(current())
      case "/pages/7/content":
        return body(storedBody)
      case "/pages/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/pages/7/revisions/1":
      case "/pages/7/revisions/2":
        // The same fields for both: the comparison is the panel's own test's.
        return Response.json({
          ...revision,
          revision_no: Number(path.at(-1)),
        })
      case "/pages/7/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const queryClient = new QueryClient()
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
  const menuItemReads = () =>
    fetch.mock.calls.filter(([input]) =>
      String(input).endsWith("/pages/7/menu-items")
    ).length
  return { router, saves, reads, menuItemReads, queryClient }
}

/** The title input, once the form is on screen. */
const titleInput = () => screen.findByRole("textbox", { name: /^Cím/ })

/** The slug input. */
const slugInput = () => screen.getByRole("textbox", { name: /^URL-név/ })

/** The internal note's input. */
const noteInput = () =>
  screen.getByRole("textbox", { name: /^Belső megjegyzés/ })

/** The SEO description's textarea. */
const descriptionInput = () =>
  screen.getByRole("textbox", { name: /^SEO-leírás/ })

/** „Közzétéve”. */
const publishedSwitch = () =>
  screen.getByRole("switch", { name: hu.enums.page_state.published })

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/**
 * Replaces the text of an input.
 *
 * @param input - the input.
 * @param text - what to type; empty to leave it empty.
 */
async function retype(input: HTMLElement, text: string): Promise<void> {
  await userEvent.clear(input)
  if (text !== "") {
    await userEvent.type(input, text)
  }
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("movesSlug", () => {
  it.each([
    ["the stored slug", "menza", false],
    [
      "the stored slug with the white space that the server trims",
      " menza\n",
      false,
    ],
    ["another slug", "ebedlo", true],
    ["the stored slug in capitals, which the server refuses", "Menza", true],
    // An edit cannot save an empty slug: the input is required.
    ["an empty slug", "", false],
    ["a slug of white space only", " \t", false],
    ["an emptied input", null, false],
    ["no value", undefined, false],
  ])("tells whether %s moves the page", (_what, typed, moves) => {
    expect(movesSlug(typed, "menza")).toBe(moves)
  })
})

describe("creating a page", () => {
  it("requires the title only, starts hidden, and refuses an empty title without a request", async () => {
    const { saves } = mount("/admin/pages/create")
    expect(
      await screen.findByRole("heading", { name: "Oldal létrehozása" })
    ).toBeInTheDocument()
    expect(await titleInput()).toBeRequired()
    for (const input of [slugInput(), noteInput(), descriptionInput()]) {
      expect(input).not.toBeRequired()
    }
    expect(descriptionInput().tagName).toBe("TEXTAREA")
    expect(publishedSwitch()).not.toBeChecked()
    // The help texts under the inputs (SHR-08).
    expect(slugInput()).toHaveAccessibleDescription(help.slug)
    expect(noteInput()).toHaveAccessibleDescription(help.internal_note)
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      1
    )
    expect(saves).toEqual([])
  })

  it("sends the untouched slug, note and description as none, so the server makes the slug (SHR-09)", async () => {
    const { router, saves } = mount("/admin/pages/create")
    await userEvent.type(await titleInput(), "Menza")
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/pages")
    })
    expect(saves).toEqual([
      [
        "POST /pages",
        {
          title: "Menza",
          slug: null,
          internal_note: null,
          seo_description: null,
          published: false,
        },
      ],
    ])
  })

  it("sends every field as typed, the server trims", async () => {
    const { saves } = mount("/admin/pages/create")
    await userEvent.type(await titleInput(), " Menza ")
    await userEvent.type(slugInput(), "menza-2027")
    await userEvent.type(noteInput(), "Új oldal")
    await userEvent.type(descriptionInput(), "Első sor{Enter}Második sor")
    await userEvent.click(publishedSwitch())
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "POST /pages",
          {
            title: " Menza ",
            slug: "menza-2027",
            internal_note: "Új oldal",
            seo_description: "Első sor\nMásodik sor",
            published: true,
          },
        ],
      ])
    })
  })

  it("warns about no slug change: a new page has no address yet", async () => {
    mount("/admin/pages/create")
    await userEvent.type(await titleInput(), "Menza")
    await userEvent.click(publishedSwitch())
    await userEvent.type(slugInput(), "menza")
    expect(screen.queryByText(slug_change_warning)).toBeNull()
    expect(screen.queryByText(open_on_site)).toBeNull()
  })
})

describe("editing a page", () => {
  it("shows the stored fields and sends them with the version, never the id or the address", async () => {
    const { saves } = mount("/admin/pages/7")
    expect(await titleInput()).toHaveValue(PAGE.title)
    expect(slugInput()).toHaveValue(PAGE.slug)
    expect(noteInput()).toHaveValue(PAGE.internal_note)
    expect(descriptionInput()).toHaveValue(PAGE.seo_description)
    expect(publishedSwitch()).toBeChecked()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /pages/7",
          {
            title: PAGE.title,
            slug: PAGE.slug,
            internal_note: PAGE.internal_note,
            seo_description: PAGE.seo_description,
            published: true,
            version: PAGE.version,
          },
        ],
      ])
    })
  })

  it("keeps the slug when the title changes (PAGE-01)", async () => {
    const { saves } = mount("/admin/pages/7")
    await retype(await titleInput(), "Ebédlő")
    expect(slugInput()).toHaveValue(PAGE.slug)
    expect(screen.queryByText(slug_change_warning)).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /pages/7",
          expect.objectContaining({ title: "Ebédlő", slug: PAGE.slug }),
        ],
      ])
    })
  })

  it("requires the slug, which only a create makes from the title (ADR 0018 §2.3)", async () => {
    const { saves } = mount("/admin/pages/7")
    expect(await titleInput()).toBeRequired()
    expect(slugInput()).toBeRequired()
    for (const input of [noteInput(), descriptionInput()]) {
      expect(input).not.toBeRequired()
    }
    expect(slugInput()).toHaveAccessibleDescription(help.slug_edit)
    await userEvent.clear(slugInput())
    await click(save_and_edit)
    await waitFor(() => {
      expect(slugInput()).toHaveAccessibleDescription(
        expect.stringContaining(hu.ra.validation.required)
      )
    })
    expect(saves).toEqual([])
  })

  it("sends an emptied note and description as none", async () => {
    const { saves } = mount("/admin/pages/7")
    await titleInput()
    for (const input of [noteInput(), descriptionInput()]) {
      await userEvent.clear(input)
    }
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /pages/7",
          {
            title: PAGE.title,
            slug: PAGE.slug,
            internal_note: null,
            seo_description: null,
            published: true,
            version: PAGE.version,
          },
        ],
      ])
    })
  })

  it("warns while a published page's slug differs from the stored one", async () => {
    mount("/admin/pages/7")
    await titleInput()
    expect(screen.queryByText(slug_change_warning)).toBeNull()
    await retype(slugInput(), "ebedlo")
    expect(await screen.findByText(slug_change_warning)).toHaveAttribute(
      "role",
      "status"
    )
    // White space that the server trims moves nothing.
    await retype(slugInput(), " menza ")
    await waitFor(() => {
      expect(screen.queryByText(slug_change_warning)).toBeNull()
    })
    // An emptied slug moves nothing: the required input refuses it.
    await userEvent.clear(slugInput())
    await waitFor(() => {
      expect(screen.queryByText(slug_change_warning)).toBeNull()
    })
    // The stored page counts, not the form's switch: hiding it now still
    // ends its old address.
    await userEvent.type(slugInput(), "ebedlo")
    expect(await screen.findByText(slug_change_warning)).toBeInTheDocument()
    await userEvent.click(publishedSwitch())
    expect(screen.getByText(slug_change_warning)).toBeInTheDocument()
  })

  it("does not warn about a hidden page's slug", async () => {
    mount("/admin/pages/7", { page: { ...PAGE, published: false } })
    await titleInput()
    await retype(slugInput(), "ebedlo")
    await userEvent.click(publishedSwitch())
    expect(screen.queryByText(slug_change_warning)).toBeNull()
  })

  it("opens a published page on the public site in a new tab", async () => {
    mount("/admin/pages/7")
    const link = await screen.findByRole("link", { name: open_on_site })
    expect(link).toHaveAttribute("href", PAGE.public_url)
    expect(link).toHaveAttribute("target", "_blank")
    expect(link).toHaveAttribute("rel", "noopener noreferrer")
    // No „Törlés”: the pages' trash comes with its own slice.
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("disables „Megnyitás a honlapon” for a hidden page, with the reason", async () => {
    mount("/admin/pages/7", { page: { ...PAGE, published: false } })
    const button = await screen.findByRole("button", { name: open_on_site })
    expect(button).toBeDisabled()
    expect(button).toHaveAccessibleDescription(open_on_site_hidden)
    expect(screen.queryByRole("link", { name: open_on_site })).toBeNull()
    // The form's switch does not publish the page before the save.
    await userEvent.click(publishedSwitch())
    expect(button).toBeDisabled()
  })

  it("loads a revision but „Közzétéve”, names it in the notice, and saves a revert (ADR 0073)", async () => {
    const { saves } = mount("/admin/pages/7")
    await titleInput()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("Étkezés")
    })
    expect(slugInput()).toHaveValue("etkezes")
    expect(noteInput()).toHaveValue("")
    expect(descriptionInput()).toHaveValue("")
    // The revision was hidden: the page stays published.
    expect(publishedSwitch()).toBeChecked()
    const kept = hu.history.revert.kept
      .split(" |||| ")[0]
      ?.replace("%{fields}", hu.enums.page_state.published)
    expect(screen.getByText(String(kept))).toBeVisible()
    // The loaded slug moves the published page.
    expect(screen.getByText(slug_change_warning)).toBeInTheDocument()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /pages/7",
          {
            title: "Étkezés",
            slug: "etkezes",
            internal_note: null,
            seo_description: null,
            published: true,
            revert_of: 1,
            version: PAGE.version,
          },
        ],
      ])
    })
  })
})

describe("a refused page", () => {
  it.each([
    [
      "a slug that another page has",
      refusal(409, "page.slug_taken", "slug", { slug: "menza" }),
      slugInput,
      "Már van „menza” URL-nevű oldal. Adj meg másikat!",
    ],
    [
      "a slug of another form",
      refusal(422, "page.slug_invalid", "slug"),
      slugInput,
      hu.errors["page.slug_invalid"],
    ],
    [
      "a title that is too short",
      refusal(422, "field_too_short", "title", { min: 2 }),
      titleInput,
      "Legalább 2 karakter legyen.",
    ],
    [
      "a description that is too long",
      refusal(422, "field_too_long", "seo_description", { max: 300 }),
      descriptionInput,
      "Legfeljebb 300 karakter lehet.",
    ],
  ])("shows %s at its input", async (_what, refuse, input, message) => {
    const { router, saves } = mount("/admin/pages/create", { refuse })
    await userEvent.type(await titleInput(), "Menza")
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await input()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(router.state.location.pathname).toBe("/admin/pages/create")
    expect(saves).toHaveLength(1)
  })

  it("keeps what was typed when the page was saved elsewhere meanwhile, and saves it on purpose (ADR 0064)", async () => {
    const { saves } = mount("/admin/pages/7", {
      refuse: refusal(409, "record_changed"),
    })
    await retype(await titleInput(), "Ebédlő")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(await titleInput()).toHaveValue("Ebédlő")
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "PUT /pages/7",
      expect.objectContaining({
        title: "Ebédlő",
        version: PAGE.version,
        overwrite: true,
      }),
    ])
  })
})

describe("hidesPage", () => {
  it.each([
    ["a published page switched off", { published: true }, false, true],
    ["a published page left on", { published: true }, true, false],
    ["a hidden page left off", { published: false }, false, false],
    ["a hidden page switched on", { published: false }, true, false],
    ["a new page", undefined, false, false],
    // react-hook-form holds `null` for an input that it has no value for.
    ["a switch without a value", { published: true }, null, false],
    ["a switch with text", { published: true }, "false", false],
  ])("tells whether the form hides %s", (_what, stored, typed, hides) => {
    expect(hidesPage(stored, typed)).toBe(hides)
  })
})

describe("answeredMenuItems", () => {
  it("reads the items, and nothing from the empty answer of a sign-out", () => {
    expect(answeredMenuItems(MENU_ITEMS)).toEqual(MENU_ITEMS)
    const none = { count: 0, items: "", under_count: 0, under_items: "" }
    expect(answeredMenuItems(none)).toEqual(none)
    expect(answeredMenuItems({})).toBeNull()
    expect(answeredMenuItems({ count: 1 })).toBeNull()
    expect(answeredMenuItems({ count: 1, items: "„Menza”" })).toBeNull()
  })
})

describe("hiding a page (ADR 0018 §2.5)", () => {
  /** The warning's text for {@link MENU_ITEMS}. */
  const warning = hide_warning
    .replace("%{count}", String(MENU_ITEMS.count))
    .replace("%{items}", MENU_ITEMS.items)

  it("names the live menu items when „Közzétéve” of a published page goes off, and reads them again each time", async () => {
    const { saves, menuItemReads } = mount("/admin/pages/7")
    await titleInput()
    expect(menuItemReads()).toBe(0)
    await userEvent.click(publishedSwitch())
    const status = await screen.findByText(warning)
    expect(status).toHaveAttribute("role", "status")
    // With no item under them, it is the one line.
    expect(screen.queryByText(/alájuk tartozó menüpontok is/)).toBeNull()
    await userEvent.click(publishedSwitch())
    expect(screen.queryByText(warning)).toBeNull()
    await userEvent.click(publishedSwitch())
    expect(await screen.findByText(warning)).toBeInTheDocument()
    expect(menuItemReads()).toBe(2)
    // The warning does not stop the save.
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /pages/7", expect.objectContaining({ published: false })],
      ])
    })
  })

  it("names the items under them on a line of its own, since they disappear too (§3.5)", async () => {
    const under = { ...MENU_ITEMS, under_count: 7, under_items: "„Tablók”, …" }
    mount("/admin/pages/7", { menuItems: () => Response.json(under) })
    await titleInput()
    await userEvent.click(publishedSwitch())
    const linking = await screen.findByText(warning)
    const below = screen.getByText(
      hide_warning_under
        .replace("%{count}", "7")
        .replace("%{items}", "„Tablók”, …")
    )
    // Two lines of the one status line, the linking items first.
    expect(linking.parentElement).toBe(below.parentElement)
    expect(linking.parentElement).toHaveAttribute("role", "status")
    expect(linking.nextElementSibling).toBe(below)
  })

  it("warns of nothing when no live menu item links the page", async () => {
    const { menuItemReads } = mount("/admin/pages/7", {
      menuItems: () =>
        Response.json({ count: 0, items: "", under_count: 0, under_items: "" }),
    })
    await titleInput()
    await userEvent.click(publishedSwitch())
    await waitFor(() => {
      expect(menuItemReads()).toBe(1)
    })
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(screen.queryByText(/Rejtett oldal/)).toBeNull()
    expect(screen.queryByText(hide_warning_failed)).toBeNull()
  })

  it("says when the items could not be read, and still saves", async () => {
    // ra-core logs the rejection.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { saves } = mount("/admin/pages/7", {
      menuItems: () => new Response(null, { status: 500 }),
    })
    await titleInput()
    await userEvent.click(publishedSwitch())
    expect(await screen.findByText(hide_warning_failed)).toBeInTheDocument()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /pages/7", expect.objectContaining({ published: false })],
      ])
    })
  })

  it("reads no items for a hidden page, nor for a new one", async () => {
    const hidden = { ...PAGE, published: false }
    const { menuItemReads, router } = mount("/admin/pages/7", { page: hidden })
    await titleInput()
    await userEvent.click(publishedSwitch())
    await userEvent.click(publishedSwitch())
    await router.navigate("/admin/pages/create")
    expect(
      await screen.findByRole("heading", { name: "Oldal létrehozása" })
    ).toBeInTheDocument()
    await userEvent.click(publishedSwitch())
    await userEvent.click(publishedSwitch())
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(menuItemReads()).toBe(0)
    expect(screen.queryByText(warning)).toBeNull()
  })
})

describe("the edit page's „Törlés”", () => {
  it("stands beside „Megnyitás a honlapon” for an account that may delete pages", async () => {
    mount("/admin/pages/7", {
      me: { ...ME, access: { pages: [...(ME.access.pages ?? []), "delete"] } },
    })
    expect(
      await screen.findByRole("button", { name: hu.ra.action.delete })
    ).toBeInTheDocument()
    expect(screen.getByRole("link", { name: open_on_site })).toBeVisible()
  })

  it("is not offered to an account that may not delete pages", async () => {
    const { queryClient } = mount("/admin/pages/7")
    await screen.findByRole("link", { name: open_on_site })
    // A missing button proves nothing until the questions have their answers.
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })
})

/**
 * Opens the „Tartalom” tab once the form is on screen.
 *
 * @returns the body editor's editing surface, once the body is read.
 */
async function openBody(): Promise<HTMLElement> {
  await userEvent.click(
    await screen.findByRole("tab", { name: hu.resources.pages.tabs.content })
  )
  return screen.findByRole("textbox", {
    name: hu.resources.pages.fields.content,
  })
}

/** Turns the body's first block into a heading with the toolbar. */
async function makeHeading(): Promise<void> {
  await click(hu.editor.toolbar.heading.replace("%{level}", "2"))
}

/**
 * How many times the page read the page's body.
 *
 * @param reads - the paths read, from {@link mount}.
 */
const bodyReads = (reads: readonly string[]) =>
  reads.filter((path) => path === "/pages/7/content").length

/** The page's text without the markup, as the editor shows it. */
const STORED_TEXT = "A menza hétköznap 12-től 15 óráig van nyitva."

describe("the body on the „Tartalom” tab (PAGE-02, EDIT-01)", () => {
  it("shows the stored body that serve_content answers, and a save of the other fields sends none", async () => {
    const { saves, reads } = mount("/admin/pages/7")
    await retype(await titleInput(), "Ebédlő")
    const body = await openBody()
    expect(body).toHaveTextContent(STORED_TEXT)
    expect(body).toHaveAttribute("contenteditable", "true")
    expect(body).toHaveAccessibleDescription(hu.resources.pages.help.content)
    expect(bodyReads(reads)).toBe(1)
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    expect(saves[0]?.[1]).toMatchObject({ title: "Ebédlő" })
    expect(saves[0]?.[1]).not.toHaveProperty("content")
  })

  it("is previewed as the live site shows a page", async () => {
    mount("/admin/pages/7")
    await openBody()
    await userEvent.click(
      screen.getByRole("tab", { name: hu.editor.preview.preview })
    )
    await click(hu.editor.preview.angular)
    const frame = screen.getByTitle<HTMLIFrameElement>(
      hu.editor.preview.frame.replace("%{site}", hu.editor.preview.angular)
    )
    // Its box is narrower than that of a post (editor.md §12.1).
    expect(
      new DOMParser()
        .parseFromString(frame.srcdoc, "text/html")
        .querySelector("verseghy-information article")?.textContent
    ).toBe(STORED_TEXT)
  })

  it("saves a changed body with the page, shows the saved version without reading it again, and sends none after it", async () => {
    // Each save stores a new version, as the server's does. The stub
    // answers after `mount` has returned, so `saves` is set.
    const { saves, reads } = mount("/admin/pages/7", {
      page: () => ({
        ...PAGE,
        version: `2026-12-20T10:00:00.00000${saves.length}Z`,
      }),
    })
    const body = await openBody()
    await makeHeading()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /pages/7",
          expect.objectContaining({ content: `<h2>${STORED_TEXT}</h2>` }),
        ],
      ])
    })
    await screen.findByText(hu.ra.notification.updated.split(" |||| ")[0])
    expect(body.querySelector("h2")).toHaveTextContent(STORED_TEXT)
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

  it("warns of a body that the server refused to serve, and asks before a new one replaces it", async () => {
    // ADR 0108 Q6; research: DECISIONS R69 (D325).
    const { saves } = mount("/admin/pages/7", {
      body: () => Response.json({ content: "", refusal: "content_too_deep" }),
    })
    await openBody()
    expect(screen.getByText(hu.editor.refused.title)).toBeVisible()
    expect(
      screen.getByText(
        hu.editor.refused.body.replace(
          "%{reason}",
          hu.editor.refused.content_too_deep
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
        ["PUT /pages/7", expect.objectContaining({ content: "<h2></h2>" })],
      ])
    })
  })

  it("says when the body cannot be read, keeps the other fields savable, and reads it with „Újra”", async () => {
    // ra-core reports a failed call of the data provider on the console.
    const reported = vi.spyOn(console, "error").mockImplementation(() => {})
    let fails = true
    const { saves, reads } = mount("/admin/pages/7", {
      body: (content) =>
        fails ? refusal(503, "server_busy")() : Response.json({ content }),
    })
    await retype(await titleInput(), "Ebédlő")
    await userEvent.click(
      await screen.findByRole("tab", { name: hu.resources.pages.tabs.content })
    )
    expect(
      await screen.findByText(hu.resources.pages.content.unreadable)
    ).toBeVisible()
    expect(reported).toHaveBeenCalled()
    expect(
      screen.queryByRole("textbox", { name: hu.resources.pages.fields.content })
    ).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    expect(saves[0]?.[1]).not.toHaveProperty("content")
    fails = false
    const before = bodyReads(reads)
    await click(hu.resources.pages.content.retry)
    expect(
      await screen.findByRole("textbox", {
        name: hu.resources.pages.fields.content,
      })
    ).toHaveTextContent(STORED_TEXT)
    expect(bodyReads(reads)).toBeGreaterThan(before)
    expect(screen.queryByText(hu.resources.pages.content.unreadable)).toBeNull()
  })

  it("has no editor on the create page, which reads no body and sends none", async () => {
    const { saves, reads } = mount("/admin/pages/create")
    await userEvent.type(await titleInput(), "Menza")
    await userEvent.click(
      await screen.findByRole("tab", { name: hu.resources.pages.tabs.content })
    )
    expect(
      await screen.findByText(hu.resources.pages.content.after_create)
    ).toBeVisible()
    expect(
      screen.queryByRole("textbox", { name: hu.resources.pages.fields.content })
    ).toBeNull()
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    expect(saves[0]?.[1]).not.toHaveProperty("content")
    expect(bodyReads(reads)).toBe(0)
  })

  it("loads a revision's body in the editor's form with the other fields, and the save sends it (editor.md §12.4)", async () => {
    // The display copy, with two equal neighbours that the editor joins.
    const revision: RevisionFieldsResponse = {
      ...REVISION_FIELDS,
      fields: REVISION_FIELDS.fields.map((field) =>
        field.name === "content"
          ? { ...field, value: "<p>Régi <em>n</em><em>yitvatartás</em></p>" }
          : field
      ),
    }
    const { saves } = mount("/admin/pages/7", { revision })
    await openBody()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /pages/7",
          expect.objectContaining({
            title: "Étkezés",
            content: "<p>Régi <em>nyitvatartás</em></p>",
            revert_of: 1,
          }),
        ],
      ])
    })
  })

  it("shows a version's body in a frame, not as text of the comparison's table (editor.md §12.3)", async () => {
    mount("/admin/pages/7")
    await click(hu.history.title)
    const { content } = hu.resources.pages.fields
    const versions = within(
      await screen.findByRole("region", { name: content })
    )
    const frame = versions.getByTitle<HTMLIFrameElement>(
      hu.history.body.frame
        .replace("%{field}", content)
        .replace("%{number}", "2")
        .replace("%{site}", hu.editor.preview.frontend2)
    )
    expect(frame.srcdoc).toContain(STORED_BODY)
    expect(screen.queryByRole("rowheader", { name: content })).toBeNull()
  })

  it("asks before a version whose body came empty empties the stored body, and then saves the empty body", async () => {
    // A version from before the page's revisions held its body reads as
    // the empty body, as one whose copy the sanitiser refused does.
    const revision: RevisionFieldsResponse = {
      ...REVISION_FIELDS,
      fields: REVISION_FIELDS.fields.map((field) =>
        field.name === "content" ? { ...field, value: "" } : field
      ),
    }
    const { saves } = mount("/admin/pages/7", { revision })
    await openBody()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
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
          "PUT /pages/7",
          expect.objectContaining({ content: "<p></p>", revert_of: 1 }),
        ],
      ])
    })
  })
})
