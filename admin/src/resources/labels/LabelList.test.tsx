/**
 * The „Címkék” list (parity LBL-01; SHR-02, SHR-03, SHR-04, SHR-05) in the
 * whole admin over the fake admin API of `src/test/labels-admin.tsx`. These
 * tests check what the screen shows and what it asks for; the order and the
 * search are the server's (`tests/requests/admin_labels.rs`,
 * `e2e/labels.spec.ts`).
 */
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import type { LabelResponse } from "@/bindings/LabelResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { hu } from "@/i18n/hu"
import { accessChecksAnswered } from "@/test/access-checks"
import {
  AFTER_NAVIGATION,
  LABEL_EDITOR,
  mountLabelsAdmin,
  refusal,
} from "@/test/labels-admin"

/** 30 invented labels: more than one page of 25. */
const LABELS: readonly LabelResponse[] = Array.from(
  { length: 30 },
  (_, index) => ({
    id: index + 1,
    name: `Próbacímke ${String(index + 1).padStart(2, "0")}`,
    color: index % 2 === 0 ? "#1E88E5" : "#E53935",
  })
)

/**
 * Mounts the admin at `entry` with {@link LABELS}.
 *
 * @param entry - the initial path.
 * @param me - the signed-in account.
 * @returns as `mountLabelsAdmin`.
 */
function mountAdmin(entry: string, me?: MeResponse) {
  return mountLabelsAdmin(entry, LABELS, me)
}

/**
 * Moves the fake clock on until `text` is shown, and fails the test if that
 * takes more than 20 steps of a tenth of a second. It counts steps, so a busy
 * machine only makes it slower; `findByText` gives up after five real seconds
 * (src/test/setup.ts), which a busy machine has exceeded here. React renders
 * at the end of each `act`, so an answer that goes through several renders
 * takes several steps.
 *
 * @param text - the whole text of the element; `vi.useFakeTimers()` must have
 *   been called before the admin was mounted.
 */
async function stepUntilShown(text: string) {
  let steps = 0
  while (screen.queryByText(text) === null && steps < 20) {
    await act(() => vi.advanceTimersByTimeAsync(100))
    steps += 1
  }
  expect(screen.getByText(text)).toBeInTheDocument()
}

/** The default first request: page 1 of 25, by name, A to Zs. */
const FIRST_PAGE = "page=1&perPage=25&sort=name&order=ASC"

beforeEach(() => {
  // The kit's <Admin> keeps ra-core's list parameters in localStorage
  // (localStorageStore), which every test of this file shares: a sort that
  // one test chose would otherwise open the next one's list.
  localStorage.clear()
})

afterEach(() => {
  // For the test that takes the timers over, also when it fails.
  vi.useRealTimers()
})

describe("the „Címkék” list", () => {
  it("lists the labels by name, 25 to a page, with a swatch of each colour", async () => {
    const { api } = mountAdmin("/admin/labels")
    expect(await screen.findByText("Próbacímke 01")).toBeInTheDocument()

    expect(screen.getByRole("heading", { name: "Címkék" })).toBeInTheDocument()
    expect(new Set(api.listQueries())).toEqual(new Set([FIRST_PAGE]))

    const table = screen.getByRole("table")
    // The header row and 25 label rows.
    expect(within(table).getAllByRole("row")).toHaveLength(26)
    expect(
      within(table).getByRole("columnheader", {
        name: hu.resources.labels.fields.name,
      })
    ).toBeInTheDocument()
    expect(
      within(table).getByRole("columnheader", {
        name: hu.resources.labels.fields.color,
      })
    ).toBeInTheDocument()
    expect(within(table).queryByText("Próbacímke 26")).toBeNull()

    // The first label's colour: a swatch filled with it, and its text.
    const firstRow = within(table).getAllByRole("row")[1]
    const swatch = within(firstRow).getByTestId("label-color-swatch")
    expect(swatch).toHaveStyle({ backgroundColor: "#1E88E5" })
    expect(swatch).toHaveAttribute("aria-hidden", "true")
    expect(within(firstRow).getByText("#1E88E5")).toBeInTheDocument()

    // The pagination: 25 rows on offer, the range of the first page.
    expect(screen.getByRole("combobox")).toHaveTextContent("25")
    expect(screen.getByText("1–25 / 30")).toBeInTheDocument()
  })

  it("offers no export, and no row selection without the delete", async () => {
    mountAdmin("/admin/labels")
    await screen.findByText("Próbacímke 01")
    expect(
      screen.queryByRole("button", { name: hu.ra.action.export })
    ).toBeNull()
    expect(
      within(screen.getByRole("table")).queryAllByRole("checkbox")
    ).toEqual([])
  })

  it("leads to the forms: „Új”, each row's „Szerkesztés” and a click on the row", async () => {
    const { router } = mountAdmin("/admin/labels")
    const cell = await screen.findByText("Próbacímke 02")
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", "/admin/labels/create")
    const row = cell.closest("tr") as HTMLElement
    expect(
      await within(row).findByRole("link", { name: hu.ra.action.edit })
    ).toHaveAttribute("href", "/admin/labels/2")
    await userEvent.click(cell)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/labels/2")
    })
  })

  it("offers no form to an account that may only list", async () => {
    const { router, queryClient } = mountAdmin("/admin/labels", {
      ...LABEL_EDITOR,
      access: { labels: ["list", "show"] },
    })
    const cell = await screen.findByText("Próbacímke 02")
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("link", { name: hu.ra.action.create })).toBeNull()
    expect(screen.queryAllByRole("link", { name: hu.ra.action.edit })).toEqual(
      []
    )
    await userEvent.click(cell)
    expect(router.state.location.pathname).toBe("/admin/labels")
  })

  it("cuts a name longer than 40 characters (SHR-05)", async () => {
    mountLabelsAdmin("/admin/labels", [
      { id: 1, name: "á".repeat(64), color: "#1E88E5" },
    ])
    expect(await screen.findByText(`${"á".repeat(40)}…`)).toBeInTheDocument()
    expect(screen.queryByText("á".repeat(64))).toBeNull()
  })

  it("sorts by a column header, and a second click turns the order round", async () => {
    const { api, router } = mountAdmin("/admin/labels")
    await screen.findByText("Próbacímke 01")

    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.color })
    )
    await waitFor(() => {
      expect(api.listQueries()).toContain(
        "page=1&perPage=25&sort=color&order=ASC"
      )
    }, AFTER_NAVIGATION)

    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.color })
    )
    await waitFor(() => {
      expect(api.listQueries()).toContain(
        "page=1&perPage=25&sort=color&order=DESC"
      )
    }, AFTER_NAVIGATION)

    // Another column sorts A to Zs again. That page may come from ra-core's
    // cache, so the list's address says what it shows.
    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.name })
    )
    await waitFor(() => {
      const shown = new URLSearchParams(router.state.location.search)
      expect([
        shown.get("sort"),
        shown.get("order"),
        shown.get("page"),
      ]).toEqual(["name", "ASC", "1"])
    }, AFTER_NAVIGATION)
    // Every request asked for one of the two sortable fields of the
    // server's allow-list (domain::labels::LIST), never for `id` alone.
    for (const query of api.listQueries()) {
      expect(new URLSearchParams(query).get("sort")).toMatch(/^(name|color)$/)
    }
  })

  it("pages forward with the next-page link, keeping the order", async () => {
    const { api } = mountAdmin("/admin/labels")
    await screen.findByText("Próbacímke 01")

    // The kit renders its page links as Base UI buttons: the anchor carries
    // `role="button"`, so it is found by that role.
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.navigation.next })
    )
    expect(
      await screen.findByText("Próbacímke 26", undefined, AFTER_NAVIGATION)
    ).toBeInTheDocument()
    expect(api.listQueries()).toContain("page=2&perPage=25&sort=name&order=ASC")
    expect(screen.getByText("26–30 / 30")).toBeInTheDocument()
    expect(screen.queryByText("Próbacímke 01")).toBeNull()
  })

  it("searches by name from the first page, and an emptied box lists every label again (SHR-04)", async () => {
    const { api, router } = mountAdmin("/admin/labels?page=2&perPage=25")
    await screen.findByText("Próbacímke 26")
    const box = screen.getByRole("textbox", { name: hu.ra.action.search })

    await userEvent.type(box, "ünnep %")
    await waitFor(() => {
      expect(api.listQueries()).toContain(`${FIRST_PAGE}&q=%C3%BCnnep+%25`)
    }, AFTER_NAVIGATION)

    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.clear_search })
    )
    expect(box).toHaveValue("")
    // The whole first page may come from ra-core's cache, so the list's
    // address says what it shows.
    await waitFor(() => {
      const shown = new URLSearchParams(router.state.location.search)
      expect([shown.get("filter"), shown.get("page")]).toEqual(["{}", "1"])
    }, AFTER_NAVIGATION)
  })

  it("says in Hungarian why the server refused a search term", async () => {
    // ra-core also logs a refused list request to the console.
    const logged = vi.spyOn(console, "error").mockImplementation(() => {})
    // The test moves the clock itself, so no wait in it depends on how fast
    // the machine renders.
    vi.useFakeTimers()
    const { api } = mountAdmin("/admin/labels")
    await stepUntilShown("Próbacímke 01")
    const refuse = refusal(422, "search.term_too_long", "q")
    api.fetch.mockImplementation(async () => refuse())
    // `fireEvent`, because user-event waits for a timer between its steps.
    fireEvent.change(
      screen.getByRole("textbox", { name: hu.ra.action.search }),
      { target: { value: "x".repeat(201) } }
    )
    // ra-core sends the term half a second after the last change.
    await stepUntilShown("A keresett kifejezés legfeljebb 200 karakter lehet.")
    expect(logged.mock.calls.map(([error]) => String(error))).toEqual([
      "HttpError: errors.search.term_too_long",
    ])
  })

  it("opens with the search term a URL asks for in the box", async () => {
    const filter = encodeURIComponent(JSON.stringify({ q: "próba" }))
    const { api } = mountAdmin(`/admin/labels?filter=${filter}`)
    await screen.findByText("Próbacímke 01")
    expect(
      screen.getByRole("textbox", { name: hu.ra.action.search })
    ).toHaveValue("próba")
    expect(api.listQueries()).toEqual([`${FIRST_PAGE}&q=pr%C3%B3ba`])
  })

  it("opens the page size a URL asks for", async () => {
    const { api } = mountAdmin("/admin/labels?page=1&perPage=10")
    expect(await screen.findByText("Próbacímke 10")).toBeInTheDocument()
    expect(screen.queryByText("Próbacímke 11")).toBeNull()
    expect(api.listQueries()).toContain("page=1&perPage=10&sort=name&order=ASC")
  })
})

describe("the sidebar's „Címkék” entry", () => {
  it("leads to the list for an account the access map lets list labels", async () => {
    const { router } = mountAdmin("/admin")
    await screen.findByTestId("dashboard")
    const sidebar = document.querySelector('[data-sidebar="content"]')
    expect(sidebar).not.toBeNull()
    const link = await within(sidebar as HTMLElement).findByRole("link", {
      name: "Címkék",
    })
    expect(link).toHaveAttribute("href", "/admin/labels")
    await userEvent.click(link)
    expect(await screen.findByText("Próbacímke 01")).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/labels")
  })

  it("is absent for an account the map does not let list labels", async () => {
    // `edit posts` reads labels only through the post form's picker: the
    // access map offers the screens to `edit labels` alone (ADR 0007 §4).
    const { api, queryClient } = mountAdmin("/admin", {
      ...LABEL_EDITOR,
      permissions: ["edit posts"],
      access: {},
    })
    await screen.findByTestId("dashboard")
    // A missing entry proves nothing until the sidebar's question about the
    // labels has its answer.
    await accessChecksAnswered(queryClient)
    const sidebar = document.querySelector('[data-sidebar="content"]')
    expect(sidebar).not.toBeNull()
    expect(
      within(sidebar as HTMLElement)
        .queryAllByRole("link")
        .map((link) => link.getAttribute("href"))
    ).toEqual(["/admin/"])
    expect(api.listQueries()).toEqual([])
  })
})
