/**
 * The „Bejegyzések” list and a post's page (parity POS-L01 to POS-L03)
 * mounted as `main.tsx` mounts the admin, over one `fetch` stub that plays
 * `/api/admin/auth/me` and `/api/admin/posts`. The stub answers the same
 * invented posts whatever the query: ordering, searching and filtering are
 * the server's (`tests/requests/admin_posts.rs`, and `e2e/posts.spec.ts`
 * against backend3). These tests check what the screens show and what they
 * ask for; the test setup fails a test on a missing Hungarian key.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { MeResponse } from "@/bindings/MeResponse"
import type { PostResponse } from "@/bindings/PostResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"

/** Two invented posts: a featured, published one and a bare draft. */
const POSTS: readonly PostResponse[] = [
  {
    id: 2,
    version: "2026-11-30T08:00:00.000001Z",
    title: "<b>Őszi</b> hír",
    description: "Alma, körte",
    color: "#1E88E5",
    index_image: "/storage/posts_images/index/0f1e.png",
    images: ["/storage/posts_images/2a3b.png"],
    label_ids: [4, 6],
    author_id: 3,
    author_name: "Csiga szakkör",
    featured: true,
    date: "2026-10-24",
    published: true,
  },
  {
    id: 1,
    version: "2026-11-30T08:00:00.000001Z",
    title: "Terv",
    description: null,
    color: "#FDD835",
    index_image: null,
    images: [],
    label_ids: [],
    author_id: null,
    author_name: null,
    featured: false,
    date: null,
    published: false,
  },
]

/** An invented writer: `edit posts` without `publish posts`. */
const ME: MeResponse = {
  pid: "5d2f8b61-90c3-4e7a-b1d4-6c8e0f2a3b4c",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit posts"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { posts: ["list", "show", "create", "edit", "history"] },
}

/** The default first request: page 1 of 25, the latest first. */
const FIRST_PAGE = "/api/admin/posts?page=1&perPage=25&sort=date&order=DESC"

/**
 * Mounts the admin at `entry`, signed in as {@link ME} unless told otherwise.
 *
 * @param entry - the initial path.
 * @param posts - the posts that the list answers.
 * @param me - the account.
 * @returns the memory router, the query client, and a function that gives the
 *   post requests sent so far (path and query).
 */
function mountAdmin(entry: string, posts = POSTS, me = ME) {
  const fetch = vi.fn<typeof globalThis.fetch>(async (input) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    switch (pathname) {
      case "/api/admin/auth/me":
        return Response.json(me)
      case "/api/admin/posts":
        return Response.json({ data: posts, total: posts.length })
      case "/api/admin/posts/defaults":
        return Response.json({ date: "2026-07-15" })
      case "/api/admin/posts/1":
        return Response.json(POSTS[1])
      // The edit page shows the post's address (`PostLink.test.tsx`).
      case "/api/admin/posts/1/link":
        return Response.json({ kind: "preview", url: null })
      case "/api/admin/posts/2":
        return Response.json(POSTS[0])
      default:
        throw new Error(`unexpected request: ${pathname}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const queryClient = new QueryClient()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: createResourceHandlers(),
          fetch,
          sessionExpiry,
        })}
        authProvider={createAuthProvider({
          apiBaseUrl: "/api/admin",
          fetch,
          sessionExpiry,
        })}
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
  return {
    router,
    queryClient,
    requests: () =>
      fetch.mock.calls
        .map(([input]) => String(input))
        .filter((url) => url !== "/api/admin/auth/me"),
  }
}

const { fields } = hu.resources.posts

/** The fields of POS-L01, which the list shows and sorts by, in its order. */
const COLUMNS = [
  "title",
  "color",
  "index_image",
  "author_name",
  "featured",
  "date",
  "published",
] as const

beforeEach(() => {
  // ra-core keeps the list parameters in localStorage, which every test of
  // this file shares.
  localStorage.clear()
})

describe("the „Bejegyzések” list", () => {
  it("shows every column of POS-L01, the latest first", async () => {
    const { queryClient, requests } = mountAdmin("/admin/posts")
    await screen.findByText("Terv")
    await accessChecksAnswered(queryClient)
    expect(
      screen.getByRole("heading", { name: "Bejegyzések" })
    ).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([FIRST_PAGE]))

    const [header, full, bare] = within(screen.getByRole("table"))
      .getAllByRole("row")
      .map((row) => [...row.querySelectorAll<HTMLElement>("th, td")])
    // The last column, without a header, has the buttons.
    expect(header.map((cell) => cell.textContent)).toEqual([
      ...COLUMNS.map((field) => fields[field]),
      "",
    ])
    // Markup in a title is shown as text.
    expect(full.map((cell) => cell.textContent)).toEqual([
      "<b>Őszi</b> hír",
      "#1E88E5",
      "",
      "Csiga szakkör",
      "",
      "2026. 10. 24.",
      "Közzétéve",
      "",
    ])
    expect(within(full[2]).getByRole("img")).toHaveAttribute(
      "src",
      "/storage/posts_images/index/0f1e.png"
    )
    expect(
      within(full[4]).getByRole("img", { name: fields.featured })
    ).toBeInTheDocument()
    // What a draft lacks is an empty cell, without a broken picture. Only a
    // draft can be edited.
    expect(bare.map((cell) => cell.textContent)).toEqual([
      "Terv",
      "#FDD835",
      "",
      "",
      "",
      "",
      "Piszkozat",
      hu.ra.action.edit,
    ])
    expect(bare.flatMap((cell) => within(cell).queryAllByRole("img"))).toEqual(
      []
    )
  })

  it("cuts a title and an author's name longer than 40 characters (SHR-05)", async () => {
    const long = "ő".repeat(41)
    const cut = `${"ő".repeat(40)}…`
    mountAdmin("/admin/posts", [
      { ...POSTS[0], title: long, author_name: long },
    ])
    // The title is still the link to the post's page.
    const link = await screen.findByRole("link", { name: cut })
    expect(within(link).getByTitle(long)).toBeInTheDocument()
    // Each tooltip has the whole text.
    expect(screen.getAllByText(cut).map(({ title }) => title)).toEqual([
      long,
      long,
    ])
  })

  it("sorts by every column it shows (SHR-03)", async () => {
    const { requests } = mountAdmin("/admin/posts")
    await screen.findByText("Terv")
    const table = within(screen.getByRole("table"))
    for (const field of COLUMNS) {
      await userEvent.click(table.getByRole("button", { name: fields[field] }))
      // The first click on the date turns its default order around.
      await waitFor(() => {
        expect(requests()).toContain(
          `/api/admin/posts?page=1&perPage=25&sort=${field}&order=ASC`
        )
      })
    }
  })

  it("lists the drafts while „Piszkozat” is pressed, beside the search (POS-L02)", async () => {
    const { requests } = mountAdmin("/admin/posts")
    await screen.findByText("Terv")
    const drafts = screen.getByRole("button", { name: "Piszkozat" })
    const box = screen.getByRole("textbox", { name: hu.ra.action.search })
    const asked = async (query: string) => {
      await waitFor(() => {
        expect(requests().at(-1)).toBe(`${FIRST_PAGE}${query}`)
      })
    }
    expect(drafts).toHaveAttribute("aria-pressed", "false")
    await userEvent.click(drafts)
    await asked("&published=false")
    expect(drafts).toHaveAttribute("aria-pressed", "true")
    await userEvent.type(box, "ősz")
    await asked("&published=false&q=%C5%91sz")
    await userEvent.click(drafts)
    await asked("&q=%C5%91sz")
    expect(drafts).toHaveAttribute("aria-pressed", "false")
    // The search form must not bring the cleared filter back.
    await userEvent.type(box, "i")
    await asked("&q=%C5%91szi")
    // Nor may the button drop the search.
    await userEvent.click(drafts)
    await asked("&q=%C5%91szi&published=false")
  })

  it("opens a post's page from its title and from its row", async () => {
    const { router } = mountAdmin("/admin/posts")
    await userEvent.click(
      await screen.findByRole("link", { name: "<b>Őszi</b> hír" })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts/2/show")
    })
    // One step back is the list: the click on the title opened the page once,
    // not a second time through the row.
    await router.navigate(-1)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts")
    })
    await userEvent.click(
      await screen.findByRole("cell", { name: "Csiga szakkör" })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts/2/show")
    })
  })
})

describe("the ways to the form", () => {
  it("are „Új” and a draft's „Szerkesztés”", async () => {
    const { router } = mountAdmin("/admin/posts")
    await screen.findByText("Terv")
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/posts/create")
    const edit = await screen.findByRole("link", { name: hu.ra.action.edit })
    expect(edit).toHaveAttribute("href", "/admin/posts/1")
    await userEvent.click(edit)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/posts/1")
    })
  })

  it("leave out the page of a published post for a writer", async () => {
    const { queryClient } = mountAdmin("/admin/posts/2/show")
    expect(await screen.findByText("Csiga szakkör")).toBeInTheDocument()
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("link", { name: hu.ra.action.edit })).toBeNull()
  })

  it("have the page of a published post with „publish posts”", async () => {
    mountAdmin("/admin/posts/2/show", POSTS, {
      ...ME,
      permissions: ["edit posts", "publish posts"],
    })
    expect(
      await screen.findByRole("link", { name: hu.ra.action.edit })
    ).toHaveAttribute("href", "/admin/posts/2")
  })
})

describe("a post's page", () => {
  it("opens at its own address with the post's fields (ADR 0004)", async () => {
    const { requests } = mountAdmin("/admin/posts/2/show")
    expect(await screen.findByText("Csiga szakkör")).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set(["/api/admin/posts/2"]))
    for (const text of [
      "Alma, körte",
      "#1E88E5",
      "2026. 10. 24.",
      "Közzétéve",
    ]) {
      expect(screen.getByText(text)).toBeInTheDocument()
    }
    expect(
      screen.getByRole("img", {
        name: "A(z) „<b>Őszi</b> hír” bejegyzés képe",
      })
    ).toBeInTheDocument()
  })
})
