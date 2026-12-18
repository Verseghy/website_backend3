/**
 * `ResourceList`, the list page of every resource: 25 rows to a page, the
 * list contract's page sizes (exactly 10, 25, 50 and 100 on offer), the
 * filter button and the access-gated „Új”
 * when the list has them, never the kit's export (parity SHR-02), no
 * pagination before the total is known, filters that stay removed, and a
 * search that neither leads back to a list that was left nor undoes a click on
 * the list.
 *
 * The test mounts the kit's `<Admin>` with backend3's layout and a probe
 * resource whose list is a `ResourceList`, over a data provider whose
 * `getList` is a spy and an auth provider that answers `canAccess` from a
 * list of allowed actions. No screen of backend3 registers the probe, so
 * its `resources.probe-items.*` labels are the only missing Hungarian keys
 * the test lets through. The last test reads the sources of
 * `src/resources/` for a screen that uses the kit's `List` instead.
 */
import { readdirSync, readFileSync } from "node:fs"
import { join, relative, resolve } from "node:path"

import { QueryClient } from "@tanstack/react-query"
import type { ReactNode } from "react"
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  Resource,
  type AuthProvider,
  type GetListParams,
  type RaRecord,
} from "ra-core"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { createSessionExpiry } from "@/auth/session-expiry"
import {
  Admin,
  DataTable,
  SearchInput,
  TextInput,
  type ListProps,
} from "@/components/admin"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createAppLayout } from "@/layout/AppLayout"
import { ADMIN_BASENAME, adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"

import { ResourceList } from "./ResourceList"
import { ToggleFilter } from "./ToggleFilter"

/** The probe resource; no screen of backend3 registers it. */
const RESOURCE = "probe-items"

/** The probe's records. */
const RECORDS: readonly RaRecord[] = [
  { id: 1, title: "Első" },
  { id: 2, title: "Második" },
]

/** How {@link mount} sets up the probe's list screen. */
interface MountOptions {
  /** The actions the account may take on the probe. */
  readonly allowed: readonly string[]
  /** Whether the probe has a create page. */
  readonly hasCreate?: boolean
  /** Whether the probe has an edit page, which a click on a row opens. */
  readonly hasEdit?: boolean
  /** Props passed to the probe's `ResourceList`. */
  readonly listProps?: Partial<ListProps> & {
    readonly filters?: ReactNode[]
  }
  /** What each `getList` waits for before it answers; nothing by default. */
  readonly answer?: Promise<void>
}

/**
 * Mounts the admin at the probe's list.
 *
 * @param options - see {@link MountOptions}.
 * @returns the `getList` spy, the query client, the missing keys reported
 *   and the memory router.
 */
function mount({
  allowed,
  hasCreate = false,
  hasEdit = false,
  listProps = {},
  answer,
}: MountOptions) {
  const getList = vi.fn(async (params: GetListParams) => {
    await answer
    const perPage = params.pagination?.perPage ?? 0
    return { data: RECORDS.slice(0, perPage), total: RECORDS.length }
  })
  const authProvider: AuthProvider = {
    login: async () => undefined,
    logout: async () => undefined,
    checkAuth: async () => undefined,
    checkError: async () => undefined,
    canAccess: async ({ action }) => allowed.includes(action),
  }
  const missingKeys: string[] = []
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  function ProbeList() {
    return (
      <ResourceList {...listProps}>
        <DataTable
          rowClick={hasEdit ? "edit" : false}
          bulkActionButtons={false}
        >
          <DataTable.Col source="title" />
        </DataTable>
      </ResourceList>
    )
  }
  function ProbeCreate() {
    return <div data-testid="probe-create" />
  }
  function ProbeEdit() {
    return <div data-testid="probe-edit" />
  }
  // The probe's handler answers without a request, so the provider's
  // `fetch` is never called and no request waits for the in-place sign-in.
  const sessionExpiry = createSessionExpiry()
  const router = createMemoryRouter(
    adminRoutes(
      <Admin
        basename={ADMIN_BASENAME}
        authProvider={authProvider}
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: { [RESOURCE]: { getList } },
          fetch: vi.fn<typeof globalThis.fetch>(),
          sessionExpiry,
        })}
        i18nProvider={createI18nProvider({
          reportMissingKeys: true,
          onMissingKey: (key) => {
            missingKeys.push(key)
          },
        })}
        queryClient={queryClient}
        // The session's activity tracker (ADR 0006 §1) listens on a target
        // that nothing dispatches on, so it never calls the refresh; nothing
        // waits for the in-place sign-in, so its dialog never asks.
        layout={createAppLayout(
          undefined,
          {
            target: new EventTarget(),
            now: () => 0,
            refresh: () => Promise.resolve(),
          },
          {
            expiry: sessionExpiry,
            account: () => undefined,
            resume: () =>
              Promise.reject(new Error("no in-place sign-in in this test")),
          }
        )}
        dashboard={() => <div data-testid="dashboard" />}
        disableTelemetry
      >
        <Resource
          name={RESOURCE}
          list={ProbeList}
          create={hasCreate ? ProbeCreate : undefined}
          edit={hasEdit ? ProbeEdit : undefined}
        />
      </Admin>
    ),
    { initialEntries: [`${ADMIN_BASENAME}/${RESOURCE}`] }
  )
  render(<RouterProvider router={router} />)
  return { getList, queryClient, missingKeys, router }
}

/**
 * The missing keys that are not the probe resource's own labels.
 *
 * @param missingKeys - what the i18n provider reported.
 * @returns the keys that a real screen would lack.
 */
function realMissingKeys(missingKeys: readonly string[]): string[] {
  return missingKeys.filter((key) => !key.startsWith(`resources.${RESOURCE}.`))
}

describe("ResourceList", () => {
  it("asks for 25 rows to a page and shows that size in the pagination", async () => {
    const { getList, missingKeys } = mount({ allowed: ["list"] })
    expect(await screen.findByText("Első")).toBeInTheDocument()
    expect(getList).toHaveBeenCalled()
    for (const [params] of getList.mock.calls) {
      expect(params.pagination).toEqual({ page: 1, perPage: 25 })
    }
    expect(screen.getByRole("combobox")).toHaveTextContent("25")
    expect(realMissingKeys(missingKeys)).toEqual([])
  })

  it("offers exactly the list contract's page sizes, 10, 25, 50 and 100, not the kit's 5 or an „all”", async () => {
    mount({ allowed: ["list"] })
    await screen.findByText("Első")
    // Without `rowsPerPageOptions`, the kit's pagination would offer 5, 10,
    // 25 and 50: 5 is refused by the server, and 100 would be missing.
    await userEvent.setup().click(screen.getByRole("combobox"))
    const options = await screen.findAllByRole("option")
    expect(options.map((option) => option.textContent?.trim())).toEqual([
      "10",
      "25",
      "50",
      "100",
    ])
  })

  it("never offers the kit's export, which would ask for 1,000 rows, and no „Új” without a create page", async () => {
    mount({ allowed: ["list", "create"] })
    await screen.findByText("Első")
    expect(
      screen.queryByRole("button", { name: hu.ra.action.export })
    ).toBeNull()
    // No create page: ResourceListActions asks nothing and renders nothing.
    expect(screen.queryByRole("link", { name: hu.ra.action.create })).toBeNull()
  })

  it("offers „Új” for a resource with a create page, to an account that may create", async () => {
    mount({ allowed: ["list", "create"], hasCreate: true })
    expect(
      await screen.findByRole("link", { name: hu.ra.action.create })
    ).toHaveAttribute("href", `${ADMIN_BASENAME}/${RESOURCE}/create`)
  })

  it("has no „Új” for an account that may not create", async () => {
    const refused = mount({ allowed: ["list"], hasCreate: true })
    await screen.findByText("Első")
    await accessChecksAnswered(refused.queryClient)
    expect(screen.queryByRole("link", { name: hu.ra.action.create })).toBeNull()
  })

  it("shows the filter button when the list has filters", async () => {
    const { missingKeys } = mount({
      allowed: ["list"],
      listProps: { filters: [<TextInput key="q" source="q" />] },
    })
    await screen.findByText("Első")
    expect(
      await screen.findByRole("button", { name: hu.ra.action.add_filter })
    ).toBeInTheDocument()
    expect(realMissingKeys(missingKeys)).toEqual([])
  })

  it("keeps a page size the screen asks for", async () => {
    const { getList } = mount({ allowed: ["list"], listProps: { perPage: 10 } })
    await screen.findByText("Első")
    await waitFor(() => {
      expect(getList.mock.calls.at(-1)?.[0].pagination).toEqual({
        page: 1,
        perPage: 10,
      })
    })
  })
})

describe("the pagination of a ResourceList", () => {
  it("shows nothing until the total is known", async () => {
    let answerNow = () => {}
    const answer = new Promise<void>((resolve) => {
      answerNow = resolve
    })
    const { getList } = mount({ allowed: ["list"], answer })
    await waitFor(() => {
      expect(getList).toHaveBeenCalled()
    })
    const pages = { name: hu.kit.pagination.label }
    // The text of a missing number is its placeholder, `%{total}`.
    expect(document.body).not.toHaveTextContent("%{")
    expect(screen.queryByRole("navigation", pages)).toBeNull()
    answerNow()
    expect(await screen.findByText("1–2 / 2")).toBeInTheDocument()
    expect(screen.getByRole("navigation", pages)).toBeInTheDocument()
  })

  it("shows nothing for a list that the server refused", async () => {
    // ra-core logs the refused request.
    const logged = vi.spyOn(console, "error").mockImplementation(() => {})
    const answer = Promise.reject(new Error("refused"))
    answer.catch(() => {})
    mount({ allowed: ["list"], answer })
    expect(await screen.findByText("refused")).toBeInTheDocument()
    expect(document.body).not.toHaveTextContent("%{")
    expect(logged).toHaveBeenCalled()
  })
})

describe("the filters of a ResourceList", () => {
  /** A search box, and a filter that the filter button adds. */
  const filters = [
    <SearchInput key="q" source="q" alwaysOn />,
    <TextInput key="kind" source="kind" label="Fajta" />,
  ]
  /** {@link filters} and the filter button „Lomtár”. */
  const filtersWithButton = [
    ...filters,
    <ToggleFilter
      key="trashed"
      source="trashed"
      value
      label="trash.name"
      alwaysOn
    />,
  ]

  /** The search box. */
  const searchBox = () =>
    screen.getByRole("textbox", { name: hu.ra.action.search })

  /** Opens the filter button's menu and returns its item `name`. */
  const findInFilterMenu = async (
    role: "menuitem" | "menuitemcheckbox",
    name: string
  ) => {
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.add_filter })
    )
    return screen.findByRole(role, { name })
  }

  /** Opens the filter button's menu and clicks its item `name`. */
  const clickInFilterMenu = async (
    role: "menuitem" | "menuitemcheckbox",
    name: string
  ) => {
    await userEvent.click(await findInFilterMenu(role, name))
  }

  /** Adds the „Fajta” filter and returns its field. */
  const addKind = async () => {
    await clickInFilterMenu("menuitemcheckbox", "Fajta")
    return screen.findByRole("textbox", { name: "Fajta" })
  }

  /** The button that removes the „Fajta” filter. */
  const removeButton = () =>
    screen.getByRole("button", { name: hu.ra.action.remove_filter })

  /** Waits until ra-core's filter form, which waits 500 ms, has sent all. */
  const settled = () =>
    act(() => new Promise((resolve) => setTimeout(resolve, 800)))

  /** Types a letter and deletes it at once, which changes no filter. */
  const typeAndDelete = async () => {
    await userEvent.type(searchBox(), "x{Backspace}")
    await settled()
  }

  /**
   * Mounts the probe's list with {@link filters}.
   *
   * @param listProps - more props of the list, such as other filters.
   * @returns the memory router, and a function that gives the filters of the
   *   requests so far, oldest first.
   */
  const mountFiltered = async (listProps: MountOptions["listProps"] = {}) => {
    const { getList, router } = mount({
      allowed: ["list", "edit"],
      hasEdit: true,
      listProps: { filters, ...listProps },
    })
    await screen.findByText("Első")
    return {
      router,
      sent: () => getList.mock.calls.map(([params]) => params.filter as object),
    }
  }

  beforeEach(() => {
    // ra-core keeps list parameters in localStorage, which the tests share.
    localStorage.clear()
  })

  afterEach(() => {
    // For the test that takes the timers over, also when it fails.
    vi.useRealTimers()
  })

  it("keeps a filter removed after a letter typed and deleted at once", async () => {
    const { sent } = await mountFiltered()
    await userEvent.type(await addKind(), "a")
    await settled()
    expect(sent().at(-1)).toEqual({ kind: "a" })
    await typeAndDelete()
    await userEvent.click(removeButton())
    await settled()
    await userEvent.type(searchBox(), "első")
    await settled()
    expect(sent().at(-1)).toEqual({ q: "első" })
    // Added again, it starts empty.
    expect(await addKind()).toHaveValue("")
  })

  it("keeps a filter removed whose value was not sent yet", async () => {
    const { sent } = await mountFiltered()
    const kind = await addKind()
    const remove = removeButton()
    // Not userEvent, which could take longer than the half second.
    fireEvent.change(kind, { target: { value: "a" } })
    fireEvent.click(remove)
    await settled()
    expect(screen.queryByRole("textbox", { name: "Fajta" })).toBeNull()
    await userEvent.type(searchBox(), "első")
    await settled()
    expect(sent().filter((filter) => "kind" in filter)).toEqual([])
    expect(sent().at(-1)).toEqual({ q: "első" })
  })

  it.each([
    ["removes its filter", {}],
    // The kit shows no field for an empty list either.
    ["empties its filter", { kind: [] }],
  ])(
    "drops a value that was not sent yet when the address %s",
    async (_what, filter) => {
      const { router, sent } = await mountFiltered()
      fireEvent.change(await addKind(), { target: { value: "a" } })
      // What „all filters removed”, a saved query or the Back button does.
      const search = new URLSearchParams({ filter: JSON.stringify(filter) })
      await act(() =>
        router.navigate(`${ADMIN_BASENAME}/${RESOURCE}?${search}`)
      )
      await settled()
      expect(sent()).not.toContainEqual({ kind: "a" })
      expect(await addKind()).toHaveValue("")
    }
  )

  it("keeps a filter removed in the filter menu whose last edit was not sent yet", async () => {
    const { sent } = await mountFiltered()
    const kind = await addKind()
    await userEvent.type(kind, "a")
    await settled()
    const item = await findInFilterMenu("menuitemcheckbox", "Fajta")
    fireEvent.change(kind, { target: { value: "ab" } })
    // userEvent, not fireEvent: the list then shows the removal, but `settled`
    // holds back the effects of that render until the half second is over.
    await userEvent.click(item)
    await settled()
    expect(sent().at(-1)).toEqual({})
  })

  it("still sends what was typed just before a filter was added", async () => {
    const { sent } = await mountFiltered()
    // Found first: the open menu hides the rest of the page from role queries.
    const box = searchBox()
    const item = await findInFilterMenu("menuitemcheckbox", "Fajta")
    fireEvent.change(box, { target: { value: "első" } })
    fireEvent.click(item)
    await screen.findByRole("textbox", { name: "Fajta" })
    await settled()
    expect(box).toHaveValue("első")
    expect(sent().at(-1)).toEqual({ q: "első" })
  })

  it("stays on a row opened just after typing in the search box", async () => {
    const { router, sent } = await mountFiltered()
    const row = screen.getByText("Első")
    // The half second after an edit passes only as this test moves the clock
    // on, so a busy machine, where the page can take longer than that to open,
    // changes nothing here.
    vi.useFakeTimers()
    fireEvent.change(searchBox(), { target: { value: "első" } })
    fireEvent.click(row)
    // In steps that end before the half second does.
    for (let step = 0; step < 20; step += 1) {
      if (screen.queryByTestId("probe-edit") !== null) break
      await act(() => vi.advanceTimersByTimeAsync(20))
    }
    expect(screen.getByTestId("probe-edit")).toBeInTheDocument()
    const { key } = router.state.location
    await act(() => vi.advanceTimersByTimeAsync(800))
    expect(screen.getByTestId("probe-edit")).toBeInTheDocument()
    expect(router.state.location.key).toBe(key)
    expect(sent()).toEqual([{}])
  })

  /** A click on the list, and what the list asks for after it. */
  const clicks = [
    {
      what: "a sort",
      button: "Title",
      asks: { sort: { field: "title", order: "ASC" } },
    },
    {
      what: "a button filter",
      button: hu.trash.name,
      asks: { filter: { q: "első", trashed: true } },
    },
    // A new search starts at its first page.
    { what: "the next page", button: hu.ra.navigation.next, asks: {} },
  ]
  /**
   * When the click comes, in milliseconds after the typing. A timer without a
   * delay takes one millisecond of the fake clock.
   */
  const moments = [
    { when: "just before the half second ends", at: 490 },
    { when: "at the end of the half second", at: 500 },
    { when: "just before the form's timer", at: 501 },
    { when: "just before ra-core's timer", at: 502 },
    { when: "just after the half second", at: 510 },
  ]

  it.each(
    clicks.flatMap((click) =>
      moments
        // Then it is the next page of the results, in the test below.
        .filter(({ at }) => at < 502 || click.button !== hu.ra.navigation.next)
        .map((moment) => ({ ...click, ...moment }))
    )
  )(
    "keeps both the search and $what clicked $when",
    async ({ button, asks, at }) => {
      const { getList } = mount({
        allowed: ["list"],
        listProps: { perPage: 1, filters: filtersWithButton },
      })
      await screen.findByText("Első")
      const clicked = screen.getByRole("button", { name: button })
      vi.useFakeTimers()
      // Inside one act, the page shows nothing of this by itself before the
      // end, as on a slow machine. The click's timer starts before the edit's,
      // so at 500 ms the click comes first, then the end of the half second,
      // and only then the timer in which ra-core changes the address.
      await act(async () => {
        setTimeout(() => fireEvent.click(clicked), at)
        fireEvent.change(searchBox(), { target: { value: "első" } })
        await vi.advanceTimersByTimeAsync(510)
      })
      await act(() => vi.advanceTimersByTimeAsync(800))
      expect(searchBox()).toHaveValue("első")
      expect(getList.mock.lastCall?.[0]).toMatchObject({
        filter: { q: "első" },
        sort: { field: "id", order: "ASC" },
        pagination: { page: 1, perPage: 1 },
        ...asks,
      })
    }
  )

  it.each(moments.filter(({ at }) => at >= 502))(
    "goes on to the next page of a search, clicked $when",
    async ({ at }) => {
      const { getList } = mount({
        allowed: ["list"],
        listProps: { perPage: 1, filters },
      })
      await screen.findByText("Első")
      const next = screen.getByRole("button", { name: hu.ra.navigation.next })
      vi.useFakeTimers()
      await act(async () => {
        setTimeout(() => fireEvent.click(next), at)
        fireEvent.change(searchBox(), { target: { value: "első" } })
        await vi.advanceTimersByTimeAsync(510)
      })
      await act(() => vi.advanceTimersByTimeAsync(800))
      expect(getList.mock.lastCall?.[0]).toMatchObject({
        filter: { q: "első" },
        pagination: { page: 2, perPage: 1 },
      })
    }
  )

  it("stays on a row whose page is not on screen when the half second ends", async () => {
    const { router, sent } = await mountFiltered()
    const path = `${ADMIN_BASENAME}/${RESOURCE}/1`
    vi.useFakeTimers()
    await act(async () => {
      fireEvent.change(searchBox(), { target: { value: "első" } })
      await vi.advanceTimersByTimeAsync(490)
      void router.navigate(path)
      await vi.advanceTimersByTimeAsync(310)
    })
    await act(() => vi.advanceTimersByTimeAsync(800))
    expect(screen.getByTestId("probe-edit")).toBeInTheDocument()
    expect(router.state.location.pathname).toBe(path)
    expect(sent()).toEqual([{}])
  })

  it("sends what was typed at the very end of the half second", async () => {
    const { sent } = await mountFiltered()
    vi.useFakeTimers()
    await act(async () => {
      fireEvent.change(searchBox(), { target: { value: "el" } })
      // Comes after the end of the half second, and before the form sends.
      setTimeout(() => {
        fireEvent.change(searchBox(), { target: { value: "első" } })
      }, 500)
      await vi.advanceTimersByTimeAsync(510)
    })
    await act(() => vi.advanceTimersByTimeAsync(800))
    expect(searchBox()).toHaveValue("első")
    expect(sent()).toEqual([{}, { q: "első" }])
  })

  it("sends what was typed just after Enter at the end of the half second", async () => {
    const { sent } = await mountFiltered()
    const box = searchBox()
    vi.useFakeTimers()
    await act(async () => {
      // Enter, the end of the half second and the last letters, in this order
      // and before any timer that the first two start.
      setTimeout(() => fireEvent.submit(box), 500)
      fireEvent.change(box, { target: { value: "el" } })
      setTimeout(
        () => fireEvent.change(box, { target: { value: "első" } }),
        500
      )
      await vi.advanceTimersByTimeAsync(510)
    })
    await act(() => vi.advanceTimersByTimeAsync(800))
    expect(box).toHaveValue("első")
    expect(sent()).toEqual([{}, { q: "első" }])
  })

  it("sends what was typed at once with a filter button, in one request", async () => {
    const { sent } = await mountFiltered({ filters: filtersWithButton })
    const button = screen.getByRole("button", { name: hu.trash.name })
    fireEvent.change(searchBox(), { target: { value: "első" } })
    fireEvent.click(button)
    await settled()
    expect(searchBox()).toHaveValue("első")
    expect(sent()).toEqual([{}, { q: "első", trashed: true }])
  })

  it("does not send a value that its field refuses with a filter button", async () => {
    const { sent } = await mountFiltered({
      filters: [
        ...filtersWithButton,
        <TextInput
          key="code"
          source="code"
          label="Kód"
          validate={() => "refused"}
          alwaysOn
        />,
      ],
    })
    await userEvent.type(screen.getByRole("textbox", { name: "Kód" }), "a")
    await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
    await settled()
    expect(sent()).toEqual([{}, { trashed: true }])
  })

  it("makes one history step of a search", async () => {
    const { router } = await mountFiltered()
    const steps: object[] = []
    router.subscribe(({ historyAction, location: { search, state } }) => {
      steps.push({ historyAction, search, state: state as unknown })
    })
    // Not userEvent, whose letters could be half a second apart.
    fireEvent.change(searchBox(), { target: { value: "első" } })
    await settled()
    const { search } = router.state.location
    expect(new URLSearchParams(search).get("filter")).toBe('{"q":"első"}')
    // ra-core's, and the one with which the form has the page show it. A
    // second "PUSH" would be a Back step that changes nothing.
    const state = { _scrollToTop: false }
    expect(steps).toEqual([
      { historyAction: "PUSH", search, state },
      { historyAction: "REPLACE", search, state },
    ])
  })

  describe("of a list that keeps them out of the address", () => {
    const listProps = {
      filters: filtersWithButton,
      disableSyncWithLocation: true,
      storeKey: false as const,
    }

    it("do not bring back a search that was removed", async () => {
      const { sent } = await mountFiltered(listProps)
      await userEvent.type(searchBox(), "első")
      await settled()
      expect(sent().at(-1)).toEqual({ q: "első" })
      await clickInFilterMenu("menuitem", hu.ra.action.remove_all_filters)
      await waitFor(() => {
        expect(searchBox()).toHaveValue("")
      })
      await userEvent.click(screen.getByRole("button", { name: hu.trash.name }))
      await settled()
      expect(sent().at(-1)).toEqual({ trashed: true })
    })

    it("leave the page that is opened next to React", async () => {
      const { router } = await mountFiltered(listProps)
      await userEvent.type(searchBox(), "első")
      await settled()
      const steps: string[] = []
      router.subscribe(({ historyAction }) => {
        steps.push(historyAction)
      })
      await userEvent.click(screen.getByText("Első"))
      expect(await screen.findByTestId("probe-edit")).toBeInTheDocument()
      // No "REPLACE", with which the form would show the page before a lazy
      // one has loaded.
      expect(steps).toEqual(["PUSH"])
    })
  })

  it("still sends what was typed just before another filter's removal", async () => {
    const { sent } = await mountFiltered()
    await userEvent.type(await addKind(), "a")
    await settled()
    const remove = removeButton()
    fireEvent.change(searchBox(), { target: { value: "első" } })
    fireEvent.click(remove)
    await settled()
    expect(searchBox()).toHaveValue("első")
    // One request, which removes the one and searches for the other.
    expect(sent().slice(-2)).toEqual([{ kind: "a" }, { q: "első" }])
  })

  it("keeps what was typed on before the list had the first part", async () => {
    const { router, sent } = await mountFiltered()
    // Typed as soon as the address has the first part, so before the form has
    // the list show it.
    await act(async () => {
      const unsubscribe = router.subscribe(() => {
        unsubscribe()
        fireEvent.change(searchBox(), { target: { value: "első" } })
      })
      fireEvent.change(searchBox(), { target: { value: "el" } })
      await new Promise((resolve) => setTimeout(resolve, 600))
    })
    expect(searchBox()).toHaveValue("első")
    await settled()
    expect(searchBox()).toHaveValue("első")
    expect(sent().slice(-2)).toEqual([{ q: "el" }, { q: "első" }])
  })

  it("empties the search box when all filters are removed, whatever was typed and deleted before", async () => {
    const { sent } = await mountFiltered()
    await userEvent.type(searchBox(), "első")
    await settled()
    await typeAndDelete()
    await clickInFilterMenu("menuitem", hu.ra.action.remove_all_filters)
    await waitFor(() => {
      expect(searchBox()).toHaveValue("")
    })
    await userEvent.type(await addKind(), "a")
    await settled()
    expect(sent().at(-1)).toEqual({ kind: "a" })
  })

  it("follows the address, as on the Back button, and sends nothing for it", async () => {
    const { router } = await mountFiltered()
    await userEvent.type(searchBox(), "első")
    await settled()
    await typeAndDelete()
    await act(() => router.navigate(`${ADMIN_BASENAME}/${RESOURCE}?page=1`))
    await waitFor(() => {
      expect(searchBox()).toHaveValue("")
    })
    await act(() => router.navigate(-1))
    await waitFor(() => {
      expect(searchBox()).toHaveValue("első")
    })
    const { key } = router.state.location
    await settled()
    expect(router.state.location.key).toBe(key)
  })
})

const SRC = resolve(import.meta.dirname, "..")

/**
 * Lists the TypeScript sources under `dir`, without tests.
 *
 * @param dir - the directory to walk.
 * @returns absolute file paths.
 */
function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name)
    if (entry.isDirectory()) {
      return sources(path)
    }
    return /\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name)
      ? [path]
      : []
  })
}

/**
 * An import of the kit's `List` component (not `ListPagination`, not the
 * `ListProps` type), from the kit's index or from its `list` file.
 */
const KIT_LIST_IMPORT =
  /import\s*\{[^}]*(?<![\w.])List(?![\w])[^}]*\}\s*from\s*["']@\/components\/admin(?:\/list)?["']/

describe("the resource screens", () => {
  it("use ResourceList, never the kit's List, whose defaults the list contract refuses", () => {
    const resources = join(SRC, "resources")
    const offenders = sources(resources)
      .filter((file) => file !== join(resources, "ResourceList.tsx"))
      .filter((file) => KIT_LIST_IMPORT.test(readFileSync(file, "utf8")))
      .map((file) => relative(SRC, file))
    expect(offenders).toEqual([])
  })

  it("recognises an import of the kit's List, and nothing else", () => {
    expect(
      KIT_LIST_IMPORT.test(
        'import { DataTable, List } from "@/components/admin"'
      )
    ).toBe(true)
    expect(
      KIT_LIST_IMPORT.test(
        'import {\n  List,\n} from "@/components/admin/list"'
      )
    ).toBe(true)
    expect(
      KIT_LIST_IMPORT.test(
        'import { ListPagination, type ListProps } from "@/components/admin"'
      )
    ).toBe(false)
    expect(
      KIT_LIST_IMPORT.test('import { List } from "@/resources/ResourceList"')
    ).toBe(false)
  })

  it("scans the screens (guards against a broken walk)", () => {
    expect(
      sources(join(SRC, "resources")).map((file) => relative(SRC, file))
    ).toContain(join("resources", "labels", "LabelList.tsx"))
  })
})
