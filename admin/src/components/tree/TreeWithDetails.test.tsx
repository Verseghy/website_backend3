/**
 * The generic tree screen (`./TreeWithDetails.tsx`, ADR 0018 §3.4) on its
 * own: an invented resource, `probes`, with three levels and no depth cap,
 * over a data provider whose `getTree` the test controls, and probe forms
 * that show what the screen hands them. These tests check what any tree
 * screen gets: the links of the nodes, the pane that the address names, the
 * new-record buttons and their access gate, the gate of the handles that drag
 * a node, a new create form for each parent, the read after a save, and the
 * failed reads. The menu's screen over the whole admin is tested in
 * `src/resources/menu-items/MenuTree.test.tsx`, and the drag itself in
 * `./TreeDrag.browser.test.tsx`.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  HttpError,
  ResourceDefinitionContextProvider,
  TestMemoryRouter,
  testDataProvider,
} from "ra-core"
import { useState } from "react"
import {
  Route,
  Routes,
  useLocation,
  useParams,
  type Location,
} from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { CAN_ACCESS_QUERY_KEY } from "@/auth/access-checks"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { accessChecksAnswered } from "@/test/access-checks"
import { held } from "@/test/saved-form"

import type { TreeNodeState } from "./Tree"
import type { TreeRecord } from "./tree-model"
import {
  newChildSearch,
  TreeWithDetails,
  treeQueryKey,
  type TreeFormProps,
  type TreeTrash,
  type TreeWithDetailsMessages,
} from "./TreeWithDetails"

/** The probe resource; no screen of backend3 registers it. */
const RESOURCE = "probes"

/** A probe record: a tree record with a name and a note. */
interface Probe extends TreeRecord {
  readonly id: number
  readonly name: string
  readonly note: string
}

/** Three levels: A with A1, which holds A1a; and B alone. */
const PROBES: readonly Probe[] = [
  { id: 3, parent_id: 2, position: 0, name: "A1a", note: "harmadik" },
  { id: 1, parent_id: null, position: 0, name: "A", note: "első" },
  { id: 2, parent_id: 1, position: 0, name: "A1", note: "második" },
  { id: 4, parent_id: null, position: 1, name: "B", note: "negyedik" },
]

/**
 * The screen's texts: the menu's keys, which `hu.ts` has; the screen only
 * passes them to the translation.
 */
const MESSAGES: TreeWithDetailsMessages = {
  label: "resources.menu_items.tree.label",
  newTopLevel: "resources.menu_items.tree.new_top_level",
  newChild: "resources.menu_items.tree.new_child",
  pick: "resources.menu_items.tree.pick",
  empty: "resources.menu_items.tree.empty",
  failed: "resources.menu_items.tree.failed",
}

const { tree } = hu.resources.menu_items

/** The Hungarian tree with a name for the probe resource, for the title. */
const MESSAGE_TREE = {
  ...hu,
  resources: { ...hu.resources, [RESOURCE]: { name: "Próba |||| Próbák" } },
}

/** How many times a probe form has mounted, over the whole file. */
let mounts = 0

/**
 * Counts a probe form's mount, once per mount.
 *
 * @returns this mount's number.
 */
function useMountNumber(): number {
  const [mount] = useState(() => {
    mounts += 1
    return mounts
  })
  return mount
}

/**
 * The edit form's stand-in: the id of the address, its mount, whether the
 * breadcrumb is off, and a save button that settles at once.
 *
 * @param props - what the screen hands a form.
 * @returns the pane's content.
 */
function ProbeEdit({ disableBreadcrumb, mutationOptions }: TreeFormProps) {
  const { id } = useParams()
  const mount = useMountNumber()
  return (
    <section data-testid="pane" data-mount={mount}>
      <p>{`edit ${String(id)}${disableBreadcrumb ? " without breadcrumb" : ""}`}</p>
      <button type="button" onClick={mutationOptions.onSettled}>
        save
      </button>
    </section>
  )
}

/**
 * The create form's stand-in, which reads the address's `source` once, when
 * it mounts, as ra-core's create form does.
 *
 * @param props - what the screen hands a form.
 * @returns the pane's content.
 */
function ProbeCreate({ disableBreadcrumb }: TreeFormProps) {
  const { search } = useLocation()
  const [parent] = useState(() => {
    const source = new URLSearchParams(search).get("source")
    return source === null
      ? "top level"
      : String((JSON.parse(source) as { parent_id: unknown }).parent_id)
  })
  return (
    <section data-testid="pane">
      <p>{`create under ${parent}${disableBreadcrumb ? " without breadcrumb" : ""}`}</p>
    </section>
  )
}

/**
 * The trash list's stand-in.
 *
 * @returns a line that names it.
 */
function ProbeTrash() {
  return <p>probes in the trash</p>
}

/** The probes' trash, with the menu's key for the way back. */
const TRASH: TreeTrash = {
  list: ProbeTrash,
  back: "resources.menu_items.tree.back",
}

/** What the account may do with the probes. */
type Action = "list" | "create" | "edit" | "restore"

/** Options of {@link mountTree}. */
interface MountOptions {
  /** The initial path. */
  readonly entry?: string
  /**
   * The records of each read, in turn, or a promise of them for a read that
   * the test answers; the last one repeats.
   */
  readonly reads?: readonly (
    readonly Probe[] | Promise<readonly Probe[]> | "fails"
  )[]
  /** What the access map allows. */
  readonly actions?: readonly Action[]
  /** The answer to the question of `edit`; by default what `actions` says. */
  readonly mayEdit?: () => Promise<boolean>
  /** The trash that the screen gets; none by default. */
  readonly trash?: TreeTrash
}

/**
 * Mounts the screen for the probes at `/probes/*`.
 *
 * @param options - see {@link MountOptions}.
 * @returns the reads so far, the current location, and the query client.
 */
function mountTree({
  entry = "/probes",
  reads = [PROBES],
  actions = ["list", "create", "edit"],
  mayEdit = async () => actions.includes("edit"),
  trash,
}: MountOptions = {}) {
  let count = 0
  const getTree = vi.fn(async () => {
    const answer = reads[Math.min(count, reads.length - 1)]
    count += 1
    if (answer === "fails") {
      throw new HttpError("x", 500)
    }
    return { data: [...(await answer)] }
  })
  let location: Location | undefined
  const queryClient = createAdminQueryClient()
  // An access question that fails is not asked again: its retries take seconds.
  queryClient.setQueryDefaults(CAN_ACCESS_QUERY_KEY, { retry: false })
  render(
    <TestMemoryRouter
      initialEntries={[entry]}
      locationCallback={(current) => {
        location = current
      }}
    >
      <CoreAdminContext
        authProvider={{
          login: async () => undefined,
          logout: async () => undefined,
          checkAuth: async () => undefined,
          checkError: async () => undefined,
          canAccess: async ({ action }: { action: string }) =>
            action === "edit"
              ? mayEdit()
              : (actions as readonly string[]).includes(action),
        }}
        dataProvider={testDataProvider({ getTree })}
        i18nProvider={createI18nProvider({
          reportMissingKeys: true,
          messages: MESSAGE_TREE,
        })}
        queryClient={queryClient}
      >
        <ResourceDefinitionContextProvider
          definitions={{
            [RESOURCE]: { name: RESOURCE, hasCreate: true, hasEdit: true },
          }}
        >
          <Routes>
            <Route
              path={`/${RESOURCE}/*`}
              element={
                <TreeWithDetails<Probe>
                  resource={RESOURCE}
                  messages={MESSAGES}
                  nodeName={(probe) => probe.name}
                  nodeDescription={(probe) => probe.note}
                  renderBadges={({ node }: TreeNodeState<Probe>) =>
                    node.children.length === 0 ? <span>levél</span> : null
                  }
                  create={ProbeCreate}
                  edit={ProbeEdit}
                  trash={trash}
                />
              }
            />
          </Routes>
        </ResourceDefinitionContextProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  return {
    reads: () => getTree.mock.calls.length,
    location: () => location,
    queryClient,
  }
}

/**
 * The tree's landmark, once it is on screen.
 *
 * @returns the landmark.
 */
const findTree = () => screen.findByRole("navigation", { name: tree.label })

/**
 * The label of a node's new-child button.
 *
 * @param name - the node's name.
 * @returns the label.
 */
const newChild = (name: string) => tree.new_child.replace("%{name}", name)

/**
 * The handles of the tree's nodes.
 *
 * @param nav - the tree's landmark.
 * @returns the elements that a drag of a node can start on.
 */
const handles = (nav: HTMLElement) => nav.querySelectorAll('[draggable="true"]')

/**
 * The label of a node's expand button.
 *
 * @param name - the node's name.
 * @returns the label.
 */
const toggle = (name: string) => hu.tree.toggle.replace("%{name}", name)

describe("TreeWithDetails", () => {
  it("shows every level without a cap, each name a link to its edit address with the screen's line and badges, and asks to choose", async () => {
    mountTree()
    const nav = await findTree()
    expect(screen.getByRole("heading", { name: "Próbák" })).toBeInTheDocument()
    const links = within(nav)
      .getAllByRole("link")
      .filter((link) => /^\/probes\/\d+$/.test(link.getAttribute("href") ?? ""))
    expect(
      links.map((link) => [link.textContent, link.getAttribute("href")])
    ).toEqual([
      ["A", "/probes/1"],
      ["A1", "/probes/2"],
      ["A1a", "/probes/3"],
      ["B", "/probes/4"],
    ])
    expect(within(nav).getByText("harmadik")).toBeInTheDocument()
    // The screen's badges: here on the nodes without children.
    expect(
      within(nav)
        .getAllByText("levél")
        .map((badge) => badge.closest("li")?.querySelector("a")?.textContent)
    ).toEqual(["A1a", "B"])
    expect(screen.getByText(tree.pick)).toBeInTheDocument()
  })

  it("offers a new top-level record, and a new child under every node without a cap, each leading to the create address with its parent", async () => {
    mountTree()
    const nav = await findTree()
    expect(
      await screen.findByRole("link", { name: tree.new_top_level })
    ).toHaveAttribute("href", "/probes/create")
    for (const [name, id] of [
      ["A", 1],
      ["A1", 2],
      ["A1a", 3],
      ["B", 4],
    ] as const) {
      expect(
        await within(nav).findByRole("link", { name: newChild(name) })
      ).toHaveAttribute("href", `/probes/create${newChildSearch(id)}`)
    }
  })

  it("offers no new record to an account that may not create one", async () => {
    const { queryClient } = mountTree({ actions: ["list", "edit"] })
    const nav = await findTree()
    await accessChecksAnswered(queryClient, 2)
    expect(screen.queryByRole("link", { name: tree.new_top_level })).toBeNull()
    expect(within(nav).queryByRole("link", { name: newChild("A") })).toBeNull()
  })

  it("gives every node a handle to drag it by once the account is known to be allowed to edit, and none before", async () => {
    let answer!: (allowed: boolean) => void
    mountTree({
      mayEdit: () =>
        new Promise((resolve) => {
          answer = resolve
        }),
    })
    const nav = await findTree()
    // The question of `create`, asked by the same nodes, has its answer.
    await within(nav).findByRole("link", { name: newChild("A") })
    expect(handles(nav)).toHaveLength(0)
    answer(true)
    await waitFor(() => {
      expect(handles(nav)).toHaveLength(PROBES.length)
    })
  })

  it.each<[string, () => Promise<boolean>]>([
    ["the answer is no", () => Promise.resolve(false)],
    ["the question fails", () => Promise.reject(new Error("no answer"))],
  ])("gives no node a handle when %s", async (_name, mayEdit) => {
    const { queryClient } = mountTree({ mayEdit })
    const nav = await findTree()
    await within(nav).findByRole("link", { name: newChild("A") })
    await accessChecksAnswered(queryClient, 3)
    expect(handles(nav)).toHaveLength(0)
  })

  it("opens the edit form that the address names without its breadcrumb, a new one for another record, and reads the tree again after a save", async () => {
    const { reads, location } = mountTree()
    const nav = await findTree()
    await userEvent.click(within(nav).getByRole("link", { name: "A1" }))
    const pane = await screen.findByTestId("pane")
    expect(pane).toHaveTextContent("edit 2 without breadcrumb")
    expect(location()?.pathname).toBe("/probes/2")
    expect(within(nav).getByRole("link", { name: "A1" })).toHaveAttribute(
      "aria-current",
      "page"
    )
    const first = pane.dataset.mount
    await userEvent.click(within(nav).getByRole("link", { name: "B" }))
    await waitFor(() => {
      expect(screen.getByTestId("pane")).toHaveTextContent("edit 4")
    })
    expect(screen.getByTestId("pane").dataset.mount).not.toBe(first)
    expect(reads()).toBe(1)
    await userEvent.click(screen.getByRole("button", { name: "save" }))
    await waitFor(() => {
      expect(reads()).toBe(2)
    })
  })

  it("shows a saved node when the tree's first read, asked before the save, is answered after it", async () => {
    const first = held<readonly Probe[]>()
    const { reads } = mountTree({
      entry: "/probes/4",
      reads: [
        first.promise,
        PROBES.map((each) => (each.id === 4 ? { ...each, name: "Új" } : each)),
      ],
    })
    await userEvent.click(await screen.findByRole("button", { name: "save" }))
    first.letGo(PROBES)
    const nav = await findTree()
    expect(
      await within(nav).findByRole("link", { name: "Új" })
    ).toBeInTheDocument()
    expect(within(nav).queryByRole("link", { name: "B" })).toBeNull()
    expect(reads()).toBe(2)
  })

  it("gives each parent's button a new create form, which starts from that parent, and the top level's after it none", async () => {
    mountTree()
    const nav = await findTree()
    await userEvent.click(
      await within(nav).findByRole("link", { name: newChild("A") })
    )
    expect(await screen.findByTestId("pane")).toHaveTextContent(
      "create under 1 without breadcrumb"
    )
    // A form that ra-core mounts once would keep the first parent.
    await userEvent.click(
      within(nav).getByRole("link", { name: newChild("B") })
    )
    await waitFor(() => {
      expect(screen.getByTestId("pane")).toHaveTextContent("create under 4")
    })
    await userEvent.click(
      screen.getByRole("link", { name: tree.new_top_level })
    )
    await waitFor(() => {
      expect(screen.getByTestId("pane")).toHaveTextContent(
        "create under top level"
      )
    })
    // No node is marked while a new one is being made.
    expect(
      within(nav)
        .getAllByRole("link")
        .filter((link) => link.hasAttribute("aria-current"))
    ).toEqual([])
  })

  it("says when there is nothing in the tree", async () => {
    mountTree({ reads: [[]] })
    expect(await screen.findByText(tree.empty)).toBeInTheDocument()
    expect(screen.queryByRole("navigation", { name: tree.label })).toBeNull()
  })

  it("shows a failed first read in place of the tree, and reads again on request", async () => {
    // ra-core's useDataProvider logs a rejected call outside production;
    // this test owns the console spy and accepts exactly the refusal.
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    const { reads } = mountTree({ reads: ["fails", PROBES] })
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(tree.failed)
    expect(screen.queryByRole("navigation", { name: tree.label })).toBeNull()
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 500 })],
    ])
    await userEvent.click(
      within(alert).getByRole("button", { name: hu.ra.action.refresh })
    )
    await findTree()
    expect(screen.queryByRole("alert")).toBeNull()
    expect(reads()).toBe(2)
  })

  it("keeps the tree read before, as the user left it, under the alert of a failed later read", async () => {
    const consoleError = vi
      .spyOn(console, "error")
      .mockImplementation(() => undefined)
    const { queryClient } = mountTree({ reads: [PROBES, "fails", PROBES] })
    const nav = await findTree()
    const group = within(nav).getByRole("button", { name: toggle("A") })
    await userEvent.click(group)
    expect(within(nav).getByText("A1")).not.toBeVisible()
    // A read in the background, such as react-query's when the window
    // regains focus.
    await queryClient.refetchQueries({ queryKey: treeQueryKey(RESOURCE) })
    const alert = await screen.findByRole("alert")
    expect(alert).toHaveTextContent(tree.failed)
    expect(screen.getByRole("navigation", { name: tree.label })).toBe(nav)
    expect(group).toHaveAttribute("aria-expanded", "false")
    expect(consoleError).toHaveBeenCalledTimes(1)
    await userEvent.click(
      within(alert).getByRole("button", { name: hu.ra.action.refresh })
    )
    await waitFor(() => {
      expect(screen.queryByRole("alert")).toBeNull()
    })
    expect(group).toHaveAttribute("aria-expanded", "false")
  })

  it("asks list access, and leaves for the access-denied page on a no", async () => {
    const { location, reads } = mountTree({ actions: ["create", "edit"] })
    await waitFor(() => {
      expect(location()?.pathname).toBe("/access-denied")
    })
    expect(screen.queryByRole("navigation", { name: tree.label })).toBeNull()
    expect(reads()).toBe(0)
  })
})

describe("TreeWithDetails' trash", () => {
  it("offers „Lomtár”, which shows the trash in place of the tree and the pane, and the way back", async () => {
    const { location } = mountTree({
      entry: "/probes/2",
      actions: ["list", "edit", "restore"],
      trash: TRASH,
    })
    await findTree()
    const trashLink = await screen.findByRole("link", { name: hu.trash.name })
    expect(trashLink).toHaveAttribute("href", "/probes/trash")
    await userEvent.click(trashLink)
    expect(await screen.findByText("probes in the trash")).toBeInTheDocument()
    expect(location()?.pathname).toBe("/probes/trash")
    expect(
      screen.getByRole("region", { name: hu.trash.name })
    ).toBeInTheDocument()
    // Neither the tree nor the pane: a record in the trash has no place in
    // the tree.
    expect(screen.queryByRole("navigation", { name: tree.label })).toBeNull()
    expect(screen.queryByTestId("pane")).toBeNull()
    const back = screen.getByRole("link", { name: tree.back })
    expect(back).toHaveAttribute("href", "/probes")
    expect(screen.queryByRole("link", { name: hu.trash.name })).toBeNull()
    await userEvent.click(back)
    await findTree()
    expect(screen.queryByText("probes in the trash")).toBeNull()
    expect(location()?.pathname).toBe("/probes")
  })

  it("opens the trash that the address names", async () => {
    mountTree({
      entry: "/probes/trash",
      actions: ["list", "restore"],
      trash: TRASH,
    })
    expect(await screen.findByText("probes in the trash")).toBeInTheDocument()
    expect(screen.queryByRole("navigation", { name: tree.label })).toBeNull()
  })

  it("offers no trash to an account that may not restore, even at its address", async () => {
    const { queryClient } = mountTree({
      entry: "/probes/trash",
      actions: ["list", "create", "edit"],
      trash: TRASH,
    })
    await accessChecksAnswered(queryClient, 3)
    expect(screen.queryByText("probes in the trash")).toBeNull()
    expect(screen.queryByRole("link", { name: hu.trash.name })).toBeNull()
    expect(screen.queryByRole("link", { name: tree.back })).toBeNull()
  })

  it("offers no trash for a resource that hands none over", async () => {
    const { queryClient } = mountTree({
      actions: ["list", "create", "edit", "restore"],
    })
    await findTree()
    await accessChecksAnswered(queryClient, 2)
    expect(screen.queryByRole("link", { name: hu.trash.name })).toBeNull()
  })
})
