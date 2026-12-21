/**
 * „Másolat készítése” on the rows of the „Oldalak” list (Clone; parity
 * PAGE-01; ADR 0018 §2.4), in the whole admin over one `fetch` stub: what the
 * button sends, the copy's edit form that it opens with its notice, each
 * refusal as a notification with its values filled in that leaves the list
 * on screen, and the account that is not offered it. The copy itself is the
 * server's
 * (`tests/requests/admin_pages_clone.rs`, and `e2e/page-forms.spec.ts`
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
import type { AccessAction } from "@/bindings/AccessAction"
import type { MeResponse } from "@/bindings/MeResponse"
import type { PageResponse } from "@/bindings/PageResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"

/** An invented published page, the source. */
const SOURCE: PageResponse = {
  id: 7,
  title: "Menza",
  slug: "menza",
  internal_note: "A régi „Étkezés” helyett",
  seo_description: "A menza nyitvatartása.",
  published: true,
  public_url: "http://localhost:5150/information/menza",
  version: "2026-12-10T08:00:00.000001Z",
  updated_at: "2026-12-10T08:00:00.000001Z",
  has_menu_item: true,
}

/** Its copy, as the server answers it: hidden, with the next free slug. */
const COPY: PageResponse = {
  ...SOURCE,
  id: 8,
  slug: "menza-1",
  published: false,
  public_url: "http://localhost:5150/information/menza-1",
  version: "2026-12-10T09:00:00.000001Z",
  updated_at: "2026-12-10T09:00:00.000001Z",
  // A copy is new: no menu item links it.
  has_menu_item: false,
}

/** An invented account with `edit pages`. */
const ME: MeResponse = {
  pid: "3e9b7c51-2a4d-4f80-b6c1-7d5e9a0f2b36",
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

const CLONE = hu.ra.action.clone

/**
 * Mounts the admin at the page list over a stub that answers the copy to
 * `POST /pages/7/clone`, or `refuse`'s answer, and waits for the rows.
 *
 * @param options - `access`: the account's actions on pages, every one of
 *   them by default; `refuse`: the answer to the copy, if it is refused.
 * @returns the memory router, and the writes received so far, each as its
 *   method and path and its body as sent.
 */
async function mount({
  access = ["list", "show", "create", "edit", "history"],
  refuse,
}: {
  access?: readonly AccessAction[]
  refuse?: () => Response
} = {}) {
  const writes: [string, unknown][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      writes.push([`${method} ${path}`, init?.body])
      if (path !== "/pages/7/clone") {
        throw new Error(`unexpected write: ${method} ${path}`)
      }
      return refuse?.() ?? Response.json(COPY, { status: 201 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json({ ...ME, access: { pages: [...access] } })
      case "/pages":
        return Response.json({ data: [SOURCE], total: 1 })
      case "/pages/7":
        return Response.json(SOURCE)
      case "/pages/8":
        return Response.json(COPY)
      case "/pages/7/revisions":
      case "/pages/8/revisions":
      case "/pages/7/activity":
      case "/pages/8/activity":
        return Response.json({ data: [], total: 0 })
      // The body that the edit form's „Tartalom” tab reads (PAGE-02).
      case "/pages/7/content":
      case "/pages/8/content":
        return Response.json({ content: "<p>A menza nyitvatartása.</p>" })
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
    { initialEntries: ["/admin/pages"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Menza")
  return { router, writes }
}

/** The list's one row, below its header. */
function sourceRow(): HTMLElement {
  const row = within(screen.getByRole("table")).getAllByRole("row")[1]
  if (row === undefined) {
    throw new Error("no row")
  }
  return row
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's notices.
  localStorage.clear()
  toast.dismiss()
})

describe("„Másolat készítése”", () => {
  it("copies the row's page and opens the copy's edit form with a notice (ADR 0018 §2.4)", async () => {
    const { router, writes } = await mount()
    await userEvent.click(
      await within(sourceRow()).findByRole("button", { name: CLONE })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/pages/8")
    }, AFTER_NAVIGATION)
    // The route reads no body and states no version: the copy is a create.
    expect(writes).toEqual([["POST /pages/7/clone", "{}"]])
    expect(
      await screen.findByText(
        hu.resources.pages.cloned.replace("%{slug}", "menza-1")
      )
    ).toBeInTheDocument()
    // The copy's form, with its own slug, hidden.
    expect(
      await screen.findByRole("textbox", { name: /^URL-név/ })
    ).toHaveValue("menza-1")
    expect(
      screen.getByRole("switch", { name: hu.enums.page_state.published })
    ).not.toBeChecked()
  })

  it.each([
    [
      "slug taken twice meanwhile",
      refusal(409, "page.clone_slug_taken", null, { slug: "menza-2" }),
      hu.errors["page.clone_slug_taken"].replace("%{slug}", "menza-2"),
      "errors.page.clone_slug_taken",
    ],
    [
      "source moved to the trash meanwhile",
      refusal(404, "not_found"),
      hu.errors.not_found,
      "errors.not_found",
    ],
    // A source body that came in another way than the content write
    // service goes through the sanitiser, which may refuse it or have no
    // turn for it (editor.md §8.2, §8.3).
    [
      "source body that the sanitiser refuses",
      refusal(422, "content_too_deep", "content", { limit: 256, line: 1 }),
      hu.errors.content_too_deep
        .replace("%{line}", "1")
        .replace("%{limit}", "256"),
      "errors.content_too_deep",
    ],
    [
      "source body over the sanitiser's input limit, shown as sizes",
      refusal(422, "content_too_large", "content", {
        limit: 2_097_152,
        actual: 3_145_728,
        measured: "input",
      }),
      hu.errors.content_too_large
        .replace("%{actual}", "3 MB")
        .replace("%{limit}", "2 MB"),
      "errors.content_too_large",
    ],
    [
      "no turn at the sanitiser",
      refusal(503, "server_busy"),
      hu.errors.server_busy,
      "errors.server_busy",
    ],
  ])(
    "says why a copy was refused (%s) and stays on the list",
    async (_case, refuse, message, key) => {
      // ra-core's useDataProvider logs every rejection outside production.
      const logged = vi
        .spyOn(console, "error")
        .mockImplementation(() => undefined)
      const { router, writes } = await mount({ refuse })
      await userEvent.click(
        await within(sourceRow()).findByRole("button", { name: CLONE })
      )
      expect(await screen.findByText(message)).toBeInTheDocument()
      expect(writes).toHaveLength(1)
      expect(logged.mock.calls.map(([error]) => String(error))).toEqual([
        `HttpError: ${key}`,
      ])
      // The row's own click, which opens the edit form, did not follow it.
      await new Promise((resolve) => setTimeout(resolve, 50))
      expect(router.state.location.pathname).toBe("/admin/pages")
      expect(
        within(sourceRow()).getByRole("button", { name: CLONE })
      ).toBeEnabled()
    }
  )

  it("is not offered to an account that may not create pages", async () => {
    await mount({ access: ["list", "show", "edit"] })
    // The access question is answered from the kept map; give it a moment.
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(
      within(sourceRow()).queryByRole("button", { name: CLONE })
    ).toBeNull()
    expect(
      within(sourceRow()).getByRole("link", {
        name: hu.resources.pages.open_on_site,
      })
    ).toBeInTheDocument()
  })
})
