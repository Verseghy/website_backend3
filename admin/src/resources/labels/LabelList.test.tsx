/**
 * The „Címkék” list (parity LBL-01; SHR-02, SHR-03, SHR-05) in the whole
 * admin over the fake admin API of `src/test/labels-admin.tsx`. These tests
 * check what the screen shows and what it asks for; the order is the
 * server's (`tests/requests/admin_labels.rs`, `e2e/labels.spec.ts`).
 */
import { screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { beforeEach, describe, expect, it } from "vitest"

import type { LabelResponse } from "@/bindings/LabelResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { hu } from "@/i18n/hu"
import { accessChecksAnswered } from "@/test/access-checks"
import { LABEL_EDITOR, mountLabelsAdmin } from "@/test/labels-admin"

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

/** The default first request: page 1 of 25, by name, A to Zs. */
const FIRST_PAGE = "page=1&perPage=25&sort=name&order=ASC"

beforeEach(() => {
  // The kit's <Admin> keeps ra-core's list parameters in localStorage
  // (localStorageStore), which every test of this file shares: a sort that
  // one test chose would otherwise open the next one's list.
  localStorage.clear()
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

  it("offers no export and no row selection", async () => {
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
    })

    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.color })
    )
    await waitFor(() => {
      expect(api.listQueries()).toContain(
        "page=1&perPage=25&sort=color&order=DESC"
      )
    })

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
    })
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
    expect(await screen.findByText("Próbacímke 26")).toBeInTheDocument()
    expect(api.listQueries()).toContain("page=2&perPage=25&sort=name&order=ASC")
    expect(screen.getByText("26–30 / 30")).toBeInTheDocument()
    expect(screen.queryByText("Próbacímke 01")).toBeNull()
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
