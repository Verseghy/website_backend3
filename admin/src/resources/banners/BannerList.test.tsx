/**
 * The „Partnerbannerek” list (parity NEW-02; ADR 0082) mounted as `main.tsx`
 * mounts the admin, over one `fetch` stub that plays `/api/admin/auth/me`
 * and `/api/admin/banners`. The stub answers the same invented banners
 * whatever the query, and the moved order after a move: ordering, searching
 * and moving are the server's (`tests/requests/admin_banners.rs`,
 * `tests/requests/admin_banners_move.rs`, and `e2e/banners.spec.ts` against
 * backend3). These tests check what the screen shows and what it asks for;
 * the test setup fails a test on a missing Hungarian key.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { BannerResponse } from "@/bindings/BannerResponse"
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"
import { overtakenRead } from "@/test/overtaken-read"

import { BANNER_LIST_SORT } from "./BannerList"

/**
 * An invented banner at `position`.
 *
 * @param id - its id.
 * @param alt - its alternative text.
 * @param position - its place, from 0.
 * @returns the banner.
 */
function banner(id: number, alt: string, position: number): BannerResponse {
  return {
    id,
    image: `uploads/partnerek/${String(id)}.png`,
    image_src: `/storage/uploads/partnerek/${String(id)}.png`,
    alt,
    link: `/pages/${String(id)}`,
    height: id === 3 ? 90 : null,
    visible: id !== 5,
    position,
    version: "2026-12-18T08:00:00Z",
  }
}

/** Invented banners, in the server's default order: by place. */
const BANNERS: readonly BannerResponse[] = [
  banner(3, "Zöld iskola", 0),
  banner(5, "Alma alapítvány", 1),
  banner(4, "Csillag egyesület", 2),
]

/** The banner actions of an account with `edit banners`. */
const EDIT_BANNERS = [
  "list",
  "show",
  "create",
  "edit",
  "delete",
  "restore",
  "history",
] as const

/**
 * An invented account with `banners` access `actions`.
 *
 * @param actions - what the access map lets it do with banners.
 * @returns its `/auth/me` answer.
 */
function account(actions: readonly string[]): MeResponse {
  return {
    pid: "7b9d1f3a-5c2e-4d84-9a6b-1c3e5f7a9b2d",
    name: "Próba Szerkesztő",
    email: "bannerek@example.test",
    scope: "admin",
    roles: [],
    permissions: ["edit banners"],
    is_admin: false,
    totp_enabled: false,
    version: "2026-12-09T08:00:00.000001Z",
    access: { banners: [...actions] } as MeResponse["access"],
  }
}

const { fields, order } = hu.resources.banners

/** The default first request: page 1 of 25, by place, the first first. */
const FIRST_PAGE =
  "/api/admin/banners?page=1&perPage=25&sort=position&order=ASC"

/**
 * Mounts the admin at the banner list and waits for its rows.
 *
 * @param options - `actions`: the account's banner actions, by default
 *   those of `edit banners`; `refuseMove`: the answer to a move, if it is
 *   refused; `trashed`: the rows of the trash, answered to a request with
 *   `trashed=true`; `holdMoves`: a promise that every move waits for before
 *   it is answered, so that a test sees the screen while a move is on its
 *   way.
 * @returns the requests sent so far, each as its method and its path with
 *   the query, the bodies of the moves, the router and the query client.
 */
async function mountBanners({
  actions = EDIT_BANNERS,
  refuseMove,
  trashed = [],
  holdMoves,
}: {
  actions?: readonly string[]
  refuseMove?: () => Response
  trashed?: readonly BannerResponse[]
  holdMoves?: Promise<void>
} = {}) {
  let banners = [...BANNERS]
  const moves: unknown[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const method = init?.method ?? "GET"
    const moved = /^\/api\/admin\/banners\/(\d+)\/move$/.exec(url.pathname)
    if (method === "POST" && moved !== null) {
      const body = JSON.parse(String(init?.body)) as { index: number }
      moves.push(body)
      await holdMoves
      if (refuseMove !== undefined) {
        return refuseMove()
      }
      // The server's renumbering, as `domain::tree::plan_move` does it.
      const { index } = body
      const id = Number(moved[1])
      const others = banners.filter((row) => row.id !== id)
      const row = banners.find((candidate) => candidate.id === id)
      if (row === undefined) {
        throw new Error(`no banner ${String(id)}`)
      }
      others.splice(index, 0, row)
      banners = others.map((each, position) => ({ ...each, position }))
      return Response.json(banners.find((each) => each.id === id))
    }
    switch (url.pathname) {
      case "/api/admin/auth/me":
        return Response.json(account(actions))
      case "/api/admin/banners": {
        const rows =
          url.searchParams.get("trashed") === "true" ? trashed : banners
        return Response.json({ data: rows, total: rows.length })
      }
      default:
        if (
          /^\/api\/admin\/banners\/\d+\/(revisions|activity)$/.test(
            url.pathname
          )
        ) {
          return Response.json({ data: [], total: 0 })
        }
        throw new Error(`unexpected request: ${method} ${url.pathname}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const queryClient = createAdminQueryClient()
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
    { initialEntries: ["/admin/banners"] }
  )
  render(<RouterProvider router={router} />)
  await screen.findByText("Zöld iskola")
  // The rows show before the access answers of their buttons.
  if (actions.includes("edit")) {
    await screen.findAllByRole("button", { name: order.up })
  }
  const requests = () =>
    fetch.mock.calls
      .map(([input, init]) => `${init?.method ?? "GET"} ${String(input)}`)
      .filter((request) => !request.endsWith("/api/admin/auth/me"))
  return { requests, moves, router, queryClient }
}

/**
 * The cell texts of the table's rows, the header first.
 *
 * @returns each row's cells.
 */
function rows(): string[][] {
  return within(screen.getByRole("table"))
    .getAllByRole("row")
    .map((row) =>
      [...row.querySelectorAll("th, td")].map((cell) => cell.textContent ?? "")
    )
}

/**
 * The button of a row.
 *
 * @param text - a text of the row.
 * @param name - the button's label.
 * @returns the button.
 */
function rowButton(text: string, name: string): HTMLElement {
  const row = screen.getByText(text).closest("tr")
  if (row === null) {
    throw new Error(`no row of ${text}`)
  }
  return within(row).getByRole("button", { name })
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("the „Partnerbannerek” list", () => {
  it("opens in the banners' own order, as the server sorts by default", () => {
    expect(BANNER_LIST_SORT).toEqual({ field: "position", order: "ASC" })
  })

  it("shows each banner's place, image, texts, height and visibility in the server's order", async () => {
    const { requests } = await mountBanners()
    expect(
      screen.getByRole("heading", { name: "Partnerbannerek" })
    ).toBeInTheDocument()
    expect(new Set(requests())).toEqual(new Set([`GET ${FIRST_PAGE}`]))
    const shown = rows()
    expect(shown.map((cells) => cells.slice(1))).toEqual([
      [
        fields.position,
        fields.image,
        fields.alt,
        fields.link,
        fields.height,
        fields.visible,
        "",
      ],
      [
        "1.FelLe",
        "",
        "Zöld iskola",
        "/pages/3",
        "90 px",
        "Igen",
        expect.any(String),
      ],
      [
        "2.FelLe",
        "",
        "Alma alapítvány",
        "/pages/5",
        "Eredeti",
        "Nem",
        expect.any(String),
      ],
      [
        "3.FelLe",
        "",
        "Csillag egyesület",
        "/pages/4",
        "Eredeti",
        "Igen",
        expect.any(String),
      ],
    ])
    // The thumbnail has the banner's alternative text, from the admin's host.
    expect(
      screen.getByRole("img", { name: "Alma alapítvány" })
    ).toHaveAttribute("src", "/storage/uploads/partnerek/5.png")
  })

  it("reads what is on its way again after a move", async () => {
    const { queryClient } = await mountBanners()
    const pages = [
      overtakenRead(queryClient, ["banners", "getList", { filter: {} }]),
      overtakenRead(queryClient, ["banners", "history", "5", "getActivity"]),
    ]
    await userEvent.click(rowButton("Alma alapítvány", order.up))
    await waitFor(() => {
      expect(rowButton("Alma alapítvány", order.up)).toBeDisabled()
    })
    for (const page of pages) {
      await page.expectNewAnswer()
    }
  })

  it("moves a banner up and down with its own buttons, and reads the list again", async () => {
    const { moves, requests } = await mountBanners()
    expect(rowButton("Zöld iskola", order.up)).toBeDisabled()
    expect(rowButton("Csillag egyesület", order.down)).toBeDisabled()
    expect(rowButton("Alma alapítvány", order.up)).toHaveAttribute(
      "title",
      "„Alma alapítvány” mozgatása egy hellyel feljebb"
    )
    const reads = requests().length
    await userEvent.click(rowButton("Alma alapítvány", order.up))
    await waitFor(() => {
      expect(
        rows()
          .slice(1)
          .map((cells) => cells[3])
      ).toEqual(["Alma alapítvány", "Zöld iskola", "Csillag egyesület"])
    })
    expect(moves).toEqual([{ index: 0 }])
    expect(requests()).toContain("POST /api/admin/banners/5/move")
    expect(requests().length).toBeGreaterThan(reads + 1)
    // The pressed button now has nowhere to go: the other one has the focus.
    expect(rowButton("Alma alapítvány", order.up)).toBeDisabled()
    await waitFor(() => {
      expect(rowButton("Alma alapítvány", order.down)).toHaveFocus()
    })

    await userEvent.click(rowButton("Zöld iskola", order.down))
    await waitFor(() => {
      expect(
        rows()
          .slice(1)
          .map((cells) => cells[3])
      ).toEqual(["Alma alapítvány", "Csillag egyesület", "Zöld iskola"])
    })
    expect(moves).toEqual([{ index: 0 }, { index: 2 }])
  })

  it("shows a refused move's message, and keeps the order", async () => {
    const { moves } = await mountBanners({
      refuseMove: refusal(404, "not_found"),
    })
    // ra-core's useDataProvider logs a rejected call outside production;
    // this test owns the console spy and accepts exactly the refusal.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    await userEvent.click(rowButton("Csillag egyesület", order.up))
    expect(await screen.findByText(hu.errors.not_found)).toBeInTheDocument()
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 404 })],
    ])
    expect(moves).toEqual([{ index: 1 }])
    expect(
      rows()
        .slice(1)
        .map((cells) => cells[3])
    ).toEqual(["Zöld iskola", "Alma alapítvány", "Csillag egyesület"])
  })

  it("shows the place alone in another order, where neighbours on screen are no neighbours in the list", async () => {
    const { requests } = await mountBanners()
    await userEvent.click(
      within(screen.getByRole("table")).getByRole("button", {
        name: fields.alt,
      })
    )
    await waitFor(() => {
      expect(requests()).toContain(
        "GET /api/admin/banners?page=1&perPage=25&sort=alt&order=ASC"
      )
    })
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: order.up })).toBeNull()
    })
    expect(screen.getByText("1.")).toBeInTheDocument()
  })

  it("shows the place alone while the search box holds a term", async () => {
    const { requests } = await mountBanners()
    await userEvent.type(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      "alma"
    )
    await waitFor(() => {
      expect(requests().at(-1)).toBe(`GET ${FIRST_PAGE}&q=alma`)
    })
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: order.up })).toBeNull()
    })
  })

  it("offers no move to an account that may not edit the banners", async () => {
    await mountBanners({ actions: ["list", "show"] })
    expect(screen.queryByRole("button", { name: order.up })).toBeNull()
    expect(screen.getByText("1.")).toBeInTheDocument()
  })

  it("takes no second press while a move is on its way, on any row, and frees the buttons once it is answered", async () => {
    let answer: () => void = () => undefined
    const holdMoves = new Promise<void>((resolve) => {
      answer = resolve
    })
    const { moves, requests } = await mountBanners({ holdMoves })
    const texts = ["Zöld iskola", "Alma alapítvány", "Csillag egyesület"]
    // The buttons that the ends of the list leave enabled.
    const enabled = () =>
      texts
        .flatMap((text) => [order.up, order.down].map((name) => [text, name]))
        .map(([text, name]) => rowButton(text, name))
        .filter((button) => !(button as HTMLButtonElement).disabled)
    await userEvent.click(rowButton("Zöld iskola", order.down))
    await waitFor(() => {
      expect(rowButton("Zöld iskola", order.down)).toHaveAttribute(
        "aria-disabled",
        "true"
      )
    })
    expect(enabled()).toHaveLength(4)
    for (const button of enabled()) {
      expect(button).toHaveAttribute("aria-disabled", "true")
    }
    // The places on screen are those before the move: a press would count
    // from a place that is gone, on the same row or on another.
    await userEvent.click(rowButton("Zöld iskola", order.down))
    await userEvent.click(rowButton("Csillag egyesület", order.up))
    await userEvent.click(rowButton("Alma alapítvány", order.down))
    expect(moves).toEqual([{ index: 1 }])
    expect(requests().filter((request) => request.startsWith("POST "))).toEqual(
      ["POST /api/admin/banners/3/move"]
    )

    answer()
    await waitFor(() => {
      expect(
        rows()
          .slice(1)
          .map((cells) => cells[3])
      ).toEqual(["Alma alapítvány", "Zöld iskola", "Csillag egyesület"])
    })
    await waitFor(() => {
      for (const button of enabled()) {
        expect(button).not.toHaveAttribute("aria-disabled")
      }
    })
    expect(moves).toEqual([{ index: 1 }])
  })

  it("shows no place in the trash, where a banner keeps the place that it had when it was deleted", async () => {
    const deleted: DeletionResponse = {
      at: "2026-12-01T08:00:00Z",
      by: { kind: "user", name: "Másik Szerkesztő", active: true },
    }
    // Both were deleted from place 2, which a live banner holds now; a
    // restore would put either last.
    const { requests } = await mountBanners({
      trashed: [
        { ...banner(8, "Napfény kör", 1), deleted },
        { ...banner(9, "Hold klub", 1), deleted },
      ],
    })
    await userEvent.click(
      await screen.findByRole("button", { name: hu.trash.name })
    )
    await waitFor(() => {
      expect(requests()).toContain(`GET ${FIRST_PAGE}&trashed=true`)
    })
    for (const name of ["Napfény kör", "Hold klub"]) {
      const row = await screen.findByRole("row", { name: new RegExp(name) })
      expect(row).toHaveTextContent("Másik Szerkesztő")
      expect(within(row).queryByText(/^\d+\.$/)).toBeNull()
      expect(within(row).queryByRole("button", { name: order.up })).toBeNull()
      expect(within(row).queryByRole("button", { name: order.down })).toBeNull()
    }
    expect(screen.queryByText("2.")).toBeNull()
  })
})
