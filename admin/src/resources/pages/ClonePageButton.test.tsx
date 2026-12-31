/**
 * „Másolat készítése” on the rows of the „Oldalak” list (Clone; parity
 * PAGE-01; ADR 0018 §2.4), in the whole admin over one `fetch` stub: what the
 * button sends, the copy's edit form that it opens with its notice, each
 * refusal as a notification with its values filled in that leaves the list
 * on screen, and the account that is not offered it. The copy itself is the
 * server's
 * (`tests/requests/admin_pages_clone.rs`, and `e2e/page-forms.spec.ts`
 * against backend3).
 *
 * That one press makes one copy is tested over the list alone, in a router
 * whose next page the test holds back: between the server's answer and the
 * copy's edit form the list is still on the screen, for as long as React needs
 * to render that form. No test waits for a slow moment.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdmin,
  Resource,
  testDataProvider,
  type DataProvider,
  type Identifier,
} from "ra-core"
import { Suspense, lazy, type ReactNode } from "react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { refusalError } from "@/api/error-envelope"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { AccessAction } from "@/bindings/AccessAction"
import type { MeResponse } from "@/bindings/MeResponse"
import type { PageResponse } from "@/bindings/PageResponse"
import { Notification } from "@/components/admin/notification"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"
import { overtakenRead } from "@/test/overtaken-read"

import { PageList } from "./PageList"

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
 * @returns the memory router, the writes received so far, each as its method
 *   and path and its body as sent, and the query client.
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
  const queryClient = createAdminQueryClient()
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
    { initialEntries: ["/admin/pages"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Menza")
  return { router, writes, queryClient }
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
    })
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

  it("reads a list that is on its way again", async () => {
    const { queryClient, router } = await mount()
    const list = overtakenRead(queryClient, ["pages", "getList", {}])
    await userEvent.click(
      await within(sourceRow()).findByRole("button", { name: CLONE })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/pages/8")
    })
    await list.expectNewAnswer()
  })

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

/** The text that stands for the copy's edit form. */
const EDIT_FORM = "a másolat szerkesztő oldala"

/** Another page of the list. */
const OTHER: PageResponse = {
  ...SOURCE,
  id: 6,
  title: "Sport",
  slug: "sport",
}

/** The provider's `clone`, which each test answers. */
const clone =
  vi.fn<
    (
      resource: string,
      params: { readonly id: Identifier }
    ) => Promise<{ data: PageResponse }>
  >()

/**
 * Mounts the list of {@link SOURCE} and {@link OTHER}. The edit form stays
 * away until the test lets it come.
 *
 * @returns the current address, a step back, and what lets the form come.
 */
async function mountList() {
  let showForm: () => void = () => undefined
  const isReady = new Promise<void>((resolve) => {
    showForm = resolve
  })
  const edit = lazy(async () => {
    await isReady
    return { default: () => <p>{EDIT_FORM}</p> }
  })
  const layout = ({ children }: { readonly children?: ReactNode }) => (
    <>
      <Suspense fallback="no page">{children}</Suspense>
      <Notification />
    </>
  )
  const admin = (
    <CoreAdmin
      dataProvider={testDataProvider({
        getList: () => Promise.resolve({ data: [SOURCE, OTHER], total: 2 }),
        clone,
      } as Partial<DataProvider>)}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      layout={layout}
    >
      <Resource name="pages" list={PageList} edit={edit} />
    </CoreAdmin>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }], {
    initialEntries: ["/pages"],
  })
  render(<RouterProvider router={router} />)
  await screen.findByText(OTHER.title)
  return {
    address: () => router.state.location.pathname,
    stepBack: () => act(() => router.navigate(-1)),
    showForm: () =>
      act(async () => {
        showForm()
        await isReady
      }),
  }
}

/** The copy button of a page's row. */
const cloneButton = (page: PageResponse) =>
  within(screen.getByRole("row", { name: new RegExp(page.title) })).findByRole(
    "button",
    { name: CLONE }
  )

/**
 * Leaves time for a second request, which must not come. What must come is
 * waited for by itself, however long it takes.
 */
const settled = () =>
  act(
    () =>
      new Promise<void>((resolve) => {
        setTimeout(resolve)
      })
  )

/** Presses a button in every way that a person has. */
async function pressEveryWay(button: HTMLElement): Promise<void> {
  await userEvent.dblClick(button, { pointerEventsCheck: 0 })
  act(() => {
    button.focus()
  })
  await userEvent.keyboard("{Enter} ")
  // As assistive technology presses it.
  act(() => {
    button.click()
  })
  await settled()
}

/** Waits for the one notice of one copy. */
const expectOneNotice = () =>
  waitFor(() => {
    expect(
      [...document.querySelectorAll("[data-sonner-toast]")].map(
        ({ textContent }) => textContent
      )
    ).toEqual([hu.resources.pages.cloned.replace("%{slug}", COPY.slug)])
  })

describe("one press of „Másolat készítése”", () => {
  beforeEach(() => {
    clone.mockReset()
    clone.mockResolvedValue({ data: COPY })
  })

  it("makes one copy, also when it is pressed again while the copy's form is on its way", async () => {
    const { address, showForm } = await mountList()
    const button = await cloneButton(SOURCE)
    const enabled: boolean[] = []
    await userEvent.click(button)
    new MutationObserver(() => {
      enabled.push(button.matches(":enabled"))
    }).observe(document.body, {
      attributes: true,
      childList: true,
      subtree: true,
    })
    await waitFor(() => {
      expect(address()).toBe("/pages/8")
    })
    await settled()

    // The gap: the address is the copy's, and the list is still here.
    expect(button).toBeInTheDocument()
    await expectOneNotice()
    await pressEveryWay(button)
    expect(clone).toHaveBeenCalledOnce()

    await showForm()
    expect(await screen.findByText(EDIT_FORM)).toBeInTheDocument()
    expect(clone).toHaveBeenCalledOnce()
    await expectOneNotice()
    // Never given back, not even for the moment after the answer.
    expect(enabled).not.toContain(true)
  })

  it("makes one copy when it is pressed twice before React hears of the first press", async () => {
    const { address } = await mountList()
    const button = await cloneButton(SOURCE)
    act(() => {
      button.click()
      button.click()
    })
    await waitFor(() => {
      expect(address()).toBe("/pages/8")
    })
    await settled()
    expect(clone).toHaveBeenCalledOnce()
    await expectOneNotice()
  })

  it("copies again for an editor who steps back before the copy's form is there", async () => {
    const { address, stepBack, showForm } = await mountList()
    const button = await cloneButton(SOURCE)
    await userEvent.click(button)
    await waitFor(() => {
      expect(address()).toBe("/pages/8")
    })
    await settled()
    await stepBack()
    expect(address()).toBe("/pages")
    // The list never went away.
    expect(await cloneButton(SOURCE)).toBe(button)
    expect(button).toBeEnabled()

    await userEvent.click(button)
    await waitFor(() => {
      expect(address()).toBe("/pages/8")
    })
    expect(clone).toHaveBeenCalledTimes(2)
    await showForm()
    expect(await screen.findByText(EDIT_FORM)).toBeInTheDocument()

    // And after a step back from the form, on a list that is mounted anew.
    await stepBack()
    expect(await cloneButton(SOURCE)).toBeEnabled()
  })

  it("leaves the other rows' buttons at work", async () => {
    const { address } = await mountList()
    await userEvent.click(await cloneButton(SOURCE))
    await waitFor(() => {
      expect(address()).toBe("/pages/8")
    })
    await settled()
    const other = await cloneButton(OTHER)
    expect(other).toBeEnabled()
    clone.mockResolvedValue({ data: { ...COPY, id: 9, slug: "sport-1" } })
    await userEvent.click(other)
    await waitFor(() => {
      expect(address()).toBe("/pages/9")
    })
    expect(clone.mock.calls.map(([, { id }]) => id)).toEqual([7, 6])
  })

  it("tells nothing and stays on the list after the empty answer of a sign-out", async () => {
    // What ra-core makes of a refusal that signed the user out.
    clone.mockResolvedValue({ data: {} as PageResponse })
    const { address } = await mountList()
    const button = await cloneButton(SOURCE)
    await userEvent.click(button)
    expect(clone).toHaveBeenCalledOnce()
    await waitFor(() => {
      expect(button).toBeEnabled()
    })
    expect(address()).toBe("/pages")
    expect(toast.getToasts()).toEqual([])
  })

  it("works again at once after a refusal", async () => {
    // ra-core logs the refusal.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    clone.mockRejectedValueOnce(
      refusalError(503, {
        error: "server_busy",
        description: "no turn",
        field: null,
        params: {},
      })
    )
    const { address } = await mountList()
    const button = await cloneButton(SOURCE)
    await userEvent.click(button)
    expect(await screen.findByText(hu.errors.server_busy)).toBeInTheDocument()
    await waitFor(() => {
      expect(button).toBeEnabled()
    })
    await userEvent.click(button)
    await waitFor(() => {
      expect(address()).toBe("/pages/8")
    })
    expect(clone).toHaveBeenCalledTimes(2)
  })
})
