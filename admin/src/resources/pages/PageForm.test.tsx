/**
 * The page forms (parity PAGE-01, PAGE-02; SHR-07, SHR-09, SHR-18; ADR 0018
 * §2, ADR 0073) in the whole admin over one `fetch` stub: the fields, what
 * each save sends, the warning of a published page's moved slug,
 * „Megnyitás a honlapon”, the refusals at their inputs, a save refused for a
 * newer version, and the history with a revert that keeps „Közzétéve”. What
 * every resource form shares is tested with the labels
 * (`labels/LabelForm.test.tsx`, `history/`). The rules are the server's
 * (`tests/requests/admin_pages_write.rs`, and `e2e/page-forms.spec.ts`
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
import type { PageResponse } from "@/bindings/PageResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"

import { movesSlug } from "./PageForm"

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

/** The fields of revision 1: a hidden page with another title and slug. */
const REVISION_FIELDS: RevisionFieldsResponse = {
  revision_no: 1,
  fields: [
    { name: "title", value: "Étkezés", purged_ids: [] },
    { name: "slug", value: "etkezes", purged_ids: [] },
    { name: "internal_note", value: null, purged_ids: [] },
    { name: "seo_description", value: null, purged_ids: [] },
    { name: "published", value: false, purged_ids: [] },
  ],
}

const { save_and_back, save_and_edit } = hu.app.form
const { help, slug_change_warning, open_on_site, open_on_site_hidden } =
  hu.resources.pages

/**
 * Mounts the admin at `entry` over a stub that answers `page` to every read
 * and save of a page.
 *
 * @param entry - the initial path.
 * @param options - `page`: the stored page, {@link PAGE} by default;
 *   `refuse`: the answer to the first save, if it is refused.
 * @returns the memory router, and the saves received so far, each as its
 *   method and path and its body, parsed.
 */
function mount(
  entry: string,
  { page = PAGE, refuse }: { page?: PageResponse; refuse?: () => Response } = {}
) {
  const saves: [string, unknown][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      saves.push([`${method} ${path}`, JSON.parse(String(init?.body))])
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(page, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(ME)
      case "/pages":
        return Response.json({ data: [page], total: 1 })
      case "/pages/7":
        return Response.json(page)
      case "/pages/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/pages/7/revisions/1":
      case "/pages/7/revisions/2":
        // The same fields for both: the comparison is the panel's own test's.
        return Response.json({
          ...REVISION_FIELDS,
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
  return { router, saves }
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
    }, AFTER_NAVIGATION)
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
