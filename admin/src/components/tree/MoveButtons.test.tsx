/**
 * „Fel”, „Le”, „Beljebb” and „Kijjebb” of the generic tree screen
 * (`./MoveButtons.tsx`, ADR 0018 §3.3, §3.4) in `TreeWithDetails`, over an
 * invented resource, `probes`, and a data provider whose `getTree` and
 * `moveInTree` the test answers when it chooses: the buttons on the
 * selected node only and behind the `edit` gate, disabled where the node
 * has nowhere to go or where the depth cap rules the move out; a move to
 * another parent, shown under its new parent at once, with the focus given
 * back to the remounted node's buttons and the new parent in the status
 * line; the move shown before the server
 * answers and then the server's tree; the request; the focus that stays on
 * the button; the status line, which speaks only after the server's answer
 * and is cleared by a refusal; presses in a row, one request at a time; and
 * a refused move that is put back with its Hungarian message at once,
 * before the tree is read again (held reads show the rollback on its own),
 * also while a later press is pending, which sends no read. The menu
 * over the whole admin is tested in `src/resources/menu-items/MenuTree.test.tsx`,
 * the move itself in `./tree-moves.test.ts` and on the server.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  HttpError,
  ResourceDefinitionContextProvider,
  TestMemoryRouter,
  testDataProvider,
  useNotificationContext,
  useTranslate,
} from "ra-core"
import { Route, Routes } from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import type { TreeMoveParams } from "@/data-provider/tree-methods"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { accessChecksAnswered } from "@/test/access-checks"
import { overtakenRead } from "@/test/overtaken-read"
import { settled } from "@/test/saved-form"

import type { TreeRecord } from "./tree-model"
import { treeQueryKey } from "./tree-queries"
import {
  TreeWithDetails,
  type TreeWithDetailsMessages,
} from "./TreeWithDetails"

/** The probe resource; no screen of backend3 registers it. */
const RESOURCE = "probes"

/** A probe record: a tree record with a name. */
interface Probe extends TreeRecord {
  readonly id: number
  readonly name: string
}

/**
 * A probe.
 *
 * @param id - its id.
 * @param parent_id - its parent's id, or `null`.
 * @param position - its place among its siblings.
 * @param name - its name.
 * @returns the probe.
 */
const probe = (
  id: number,
  parent_id: number | null,
  position: number,
  name: string
): Probe => ({ id, parent_id, position, name })

/** A with A1 and A2 under it, then B and C on the top level. */
const PROBES: readonly Probe[] = [
  probe(1, null, 0, "A"),
  probe(2, 1, 0, "A1"),
  probe(3, 1, 1, "A2"),
  probe(4, null, 1, "B"),
  probe(5, null, 2, "C"),
]

/** The menu's texts, which `hu.ts` has; the screen only passes them on. */
const MESSAGES: TreeWithDetailsMessages = {
  label: "resources.menu_items.tree.label",
  newTopLevel: "resources.menu_items.tree.new_top_level",
  newChild: "resources.menu_items.tree.new_child",
  pick: "resources.menu_items.tree.pick",
  empty: "resources.menu_items.tree.empty",
  failed: "resources.menu_items.tree.failed",
}

/** The Hungarian tree with a name for the probe resource, for the title. */
const MESSAGE_TREE = {
  ...hu,
  resources: { ...hu.resources, [RESOURCE]: { name: "Próba |||| Próbák" } },
}

const UP = hu.tree.move_up
const DOWN = hu.tree.move_down
const IN = hu.tree.move_in
const OUT = hu.tree.move_out

/** A promise that the test settles. */
interface Deferred<T> {
  readonly promise: Promise<T>
  readonly resolve: (value: T) => void
  readonly reject: (error: unknown) => void
}

/**
 * A promise that the test settles.
 *
 * @returns the promise with its two ends.
 */
function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void
  let reject!: (error: unknown) => void
  const promise = new Promise<T>((done, fail) => {
    resolve = done
    reject = fail
  })
  return { promise, resolve, reject }
}

/**
 * The records after the server's move: the record's list renumbered, a
 * stand-in for the server that the test holds to its own result.
 *
 * @param records - the records before.
 * @param order - the ids of one list in their new order.
 * @returns the records, that list with positions `0..n-1`.
 */
function renumbered(records: readonly Probe[], order: readonly number[]) {
  return records.map((record) => {
    const position = order.indexOf(record.id)
    return position === -1 ? record : { ...record, position }
  })
}

/** Shows ra-core's notifications, translated as the kit's toaster does. */
function Notifications() {
  const { notifications } = useNotificationContext()
  const translate = useTranslate()
  return (
    <ul>
      {notifications.map((notification, index) => (
        <li key={index} data-testid="notification">
          {typeof notification.message === "string"
            ? translate(
                notification.message,
                notification.notificationOptions?.messageArgs
              )
            : null}
        </li>
      ))}
    </ul>
  )
}

/** The edit form's stand-in: the screen's pane needs one. */
function ProbeForm() {
  return <p>form</p>
}

/** Options of {@link mountTree}. */
interface MountOptions {
  /** The initial path: the selected node's edit address by default. */
  readonly entry?: string
  /** What the access map allows. */
  readonly actions?: readonly string[]
  /** The records that every read answers. */
  readonly records?: readonly Probe[]
  /** The screen's depth cap; none by default. */
  readonly maxDepth?: number
}

/**
 * Mounts the screen at `/probes/*` over a provider whose moves wait for the
 * test, and whose reads wait for it too once it calls `holdReads`.
 *
 * @param options - see {@link MountOptions}.
 * @returns the moves asked so far, each with the answer it waits for, the
 *   reads so far, `holdReads`, after which every read waits in `heldReads`
 *   for the test's answer, and the query client.
 */
function mountTree({
  entry = "/probes/2",
  actions = ["list", "create", "edit"],
  records = PROBES,
  maxDepth,
}: MountOptions = {}) {
  const moves: {
    params: TreeMoveParams
    answer: Deferred<{ data: Probe[] }>
  }[] = []
  const heldReads: Deferred<{ data: Probe[] }>[] = []
  let holding = false
  const getTree = vi.fn(async () => {
    if (!holding) {
      return { data: [...records] }
    }
    const answer = deferred<{ data: Probe[] }>()
    heldReads.push(answer)
    return answer.promise
  })
  const moveInTree = vi.fn(
    async (_resource: string, params: TreeMoveParams) => {
      const answer = deferred<{ data: Probe[] }>()
      moves.push({ params, answer })
      return answer.promise
    }
  )
  const queryClient = createAdminQueryClient()
  render(
    <TestMemoryRouter initialEntries={[entry]}>
      <CoreAdminContext
        authProvider={{
          login: async () => undefined,
          logout: async () => undefined,
          checkAuth: async () => undefined,
          checkError: async () => undefined,
          canAccess: async ({ action }: { action: string }) =>
            actions.includes(action),
        }}
        dataProvider={testDataProvider({ getTree, moveInTree })}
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
                  maxDepth={maxDepth}
                  messages={MESSAGES}
                  nodeName={(record) => record.name}
                  create={ProbeForm}
                  edit={ProbeForm}
                />
              }
            />
          </Routes>
          <Notifications />
        </ResourceDefinitionContextProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  return {
    moves,
    reads: () => getTree.mock.calls.length,
    holdReads: () => {
      holding = true
    },
    heldReads,
    queryClient,
  }
}

/** The refusal of a move that ra-core's notification shows in Hungarian. */
const REFUSAL = refusalError(422, {
  error: "menu.max_depth",
  description: "English text",
  field: "parentId",
  params: {},
})

/**
 * Silences ra-core's useDataProvider, which logs a rejected call outside
 * production; the test that calls it owns the spy and checks that only the
 * refusals it expects were logged.
 *
 * @returns the spy.
 */
const muteRejectionLog = () =>
  vi.spyOn(console, "error").mockImplementation(() => undefined)

/**
 * The names of the tree's links, in the order the tree shows them.
 *
 * @returns the names.
 */
async function shownOrder(): Promise<string[]> {
  const nav = await screen.findByRole("navigation", {
    name: hu.resources.menu_items.tree.label,
  })
  return within(nav)
    .getAllByRole("link")
    .filter((link) => /^\/probes\/\d+$/.test(link.getAttribute("href") ?? ""))
    .map((link) => link.textContent)
}

/**
 * The list item of the node named `name`.
 *
 * @param name - the node's name.
 * @returns its `li`.
 */
function nodeItem(name: string): HTMLElement {
  const item = screen.getByRole("link", { name }).closest("li")
  if (item === null) {
    throw new Error(`no node ${name}`)
  }
  return item
}

/**
 * The selected node's move button, once it is on screen.
 *
 * @param label - „Fel”, „Le”, „Beljebb” or „Kijjebb”.
 * @returns the button.
 */
const findMove = (label: string) => screen.findByRole("button", { name: label })

describe("MoveButtons", () => {
  it("are on the selected node only, each disabled where the node has nowhere to go", async () => {
    mountTree({ entry: "/probes/2" })
    const up = await findMove(UP)
    const down = await findMove(DOWN)
    // A1 is the first of A's two items.
    expect(within(nodeItem("A1")).getByRole("button", { name: UP })).toBe(up)
    expect(up).toBeDisabled()
    expect(down).toBeEnabled()
    expect(screen.getAllByRole("button", { name: UP })).toHaveLength(1)
    expect(up).toHaveAttribute(
      "title",
      hu.tree.move_up_help.replace("%{name}", "A1")
    )
    expect(down).toHaveAttribute(
      "title",
      hu.tree.move_down_help.replace("%{name}", "A1")
    )
  })

  it.each([
    ["/probes/4", "B", true, true],
    ["/probes/5", "C", true, false],
    ["/probes/1", "A", false, true],
    ["/probes/3", "A2", true, false],
  ] as const)(
    "at %s offer %s „Fel” %s and „Le” %s",
    async (entry, name, upEnabled, downEnabled) => {
      mountTree({ entry })
      const up = await findMove(UP)
      expect(within(nodeItem(name)).getByRole("button", { name: UP })).toBe(up)
      expect(up.hasAttribute("disabled")).toBe(!upEnabled)
      expect((await findMove(DOWN)).hasAttribute("disabled")).toBe(!downEnabled)
    }
  )

  it("are both disabled on a node alone in its list", async () => {
    mountTree({
      entry: "/probes/2",
      records: [probe(1, null, 0, "A"), probe(2, 1, 0, "A1")],
    })
    expect(await findMove(UP)).toBeDisabled()
    expect(await findMove(DOWN)).toBeDisabled()
  })

  it("are absent while no node is selected", async () => {
    const { queryClient } = mountTree({ entry: "/probes" })
    expect(await shownOrder()).toEqual(["A", "A1", "A2", "B", "C"])
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("button", { name: UP })).toBeNull()
  })

  it("are not offered to an account that may not edit", async () => {
    const { queryClient } = mountTree({ actions: ["list", "create"] })
    expect(await shownOrder()).toEqual(["A", "A1", "A2", "B", "C"])
    await accessChecksAnswered(queryClient)
    expect(screen.queryByRole("button", { name: UP })).toBeNull()
    expect(screen.queryByRole("button", { name: DOWN })).toBeNull()
  })

  it("show the move at once, send it, keep the focus, and then show the server's tree", async () => {
    const user = userEvent.setup()
    const { moves, queryClient } = mountTree({ entry: "/probes/4" })
    const down = await findMove(DOWN)
    await user.click(down)
    // Shown before the server answers.
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["A", "A1", "A2", "C", "B"])
    })
    expect(moves.map(({ params }) => params)).toEqual([
      { id: 4, parentId: null, index: 2 },
    ])
    // The status line waits for the server: the move may still be refused.
    expect(screen.getByRole("status")).toBeEmptyDOMElement()
    // B went down past C, which took its node out of the DOM and back: the
    // focus is given back, to „Fel”, since „Le” has nowhere left to go.
    expect(await findMove(DOWN)).toBeDisabled()
    await waitFor(() => {
      expect(screen.getByRole("button", { name: UP })).toHaveFocus()
    })
    // The server's tree replaces it, whatever it holds.
    const server = renumbered(PROBES, [5, 1, 4])
    moves[0].answer.resolve({ data: server })
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["C", "A", "A1", "A2", "B"])
    })
    expect(queryClient.getQueryData(treeQueryKey(RESOURCE))).toEqual(server)
    // Where the server put B, for a screen reader.
    expect(screen.getByRole("status")).toHaveTextContent(
      "„B” új helye: 3. a(z) 3 közül."
    )
  })

  it("keep the server's tree when a read that was asked before the move is answered after it, and read the node's history again", async () => {
    const { moves, holdReads, heldReads, queryClient } = mountTree({
      entry: "/probes/4",
    })
    const down = await findMove(DOWN)
    const history = overtakenRead(queryClient, [
      RESOURCE,
      "history",
      "4",
      "getActivity",
    ])
    await userEvent.click(down)
    holdReads()
    // As a page does that is opened while the move is on its way.
    void queryClient.refetchQueries({ queryKey: treeQueryKey(RESOURCE) })
    await waitFor(() => expect(heldReads).toHaveLength(1))
    moves[0].answer.resolve({ data: renumbered(PROBES, [1, 5, 4]) })
    await waitFor(() => {
      expect(screen.getByRole("status")).not.toBeEmptyDOMElement()
    })
    await history.expectNewAnswer()
    heldReads[0].resolve({ data: [...PROBES] })
    await waitFor(() => expect(queryClient.isFetching()).toBe(0))
    await settled()
    expect(await shownOrder()).toEqual(["A", "A1", "A2", "C", "B"])
    expect(heldReads).toHaveLength(1)
  })

  it("give the focus back to the pressed button when its node goes down and can go further", async () => {
    const user = userEvent.setup()
    const { moves } = mountTree({ entry: "/probes/1" })
    const down = await findMove(DOWN)
    down.focus()
    await user.keyboard("{Enter}")
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["B", "A", "A1", "A2", "C"])
    })
    await waitFor(() => {
      expect(screen.getByRole("button", { name: DOWN })).toHaveFocus()
    })
    expect(moves[0].params).toEqual({ id: 1, parentId: null, index: 1 })
  })

  it("send presses in a row one at a time, each counted in the tree the ones before it left, and show only the last answer", async () => {
    const user = userEvent.setup()
    const { moves } = mountTree({ entry: "/probes/5" })
    await user.click(await findMove(UP))
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["A", "A1", "A2", "C", "B"])
    })
    await user.click(screen.getByRole("button", { name: UP }))
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["C", "A", "A1", "A2", "B"])
    })
    // The second waits for the first's answer.
    expect(moves).toHaveLength(1)
    expect(moves[0].params).toEqual({ id: 5, parentId: null, index: 1 })
    moves[0].answer.resolve({ data: renumbered(PROBES, [1, 5, 4]) })
    await waitFor(() => {
      expect(moves).toHaveLength(2)
    })
    expect(moves[1].params).toEqual({ id: 5, parentId: null, index: 0 })
    // The first answer does not hold the second move: the tree keeps it.
    expect(await shownOrder()).toEqual(["C", "A", "A1", "A2", "B"])
    moves[1].answer.resolve({ data: renumbered(PROBES, [5, 1, 4]) })
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["C", "A", "A1", "A2", "B"])
    })
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(
        "„C” új helye: 1. a(z) 3 közül."
      )
    })
  })

  it("put a refused move back before the tree is read again, say why in Hungarian, and then read it", async () => {
    const consoleError = muteRejectionLog()
    const user = userEvent.setup()
    const { moves, reads, holdReads, heldReads, queryClient } = mountTree({
      entry: "/probes/3",
    })
    await user.click(await findMove(UP))
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["A", "A2", "A1", "B", "C"])
    })
    // The read after the refusal waits: only the rollback can put the tree
    // back meanwhile.
    holdReads()
    const before = reads()
    moves[0].answer.reject(REFUSAL)
    await waitFor(() => {
      expect(heldReads).toHaveLength(1)
    })
    expect(reads()).toBe(before + 1)
    expect(await shownOrder()).toEqual(["A", "A1", "A2", "B", "C"])
    expect(queryClient.getQueryData(treeQueryKey(RESOURCE))).toEqual(PROBES)
    expect(await screen.findByTestId("notification")).toHaveTextContent(
      hu.errors["menu.max_depth"]
    )
    // The move did not happen, so the status line says nothing of it.
    expect(screen.getByRole("status")).toBeEmptyDOMElement()
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 422 })],
    ])
    // The read's answer is the tree that counts.
    const server = renumbered(PROBES, [5, 1, 4])
    heldReads[0].resolve({ data: server })
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["C", "A", "A1", "A2", "B"])
    })
  })

  it("clear the status line of an earlier move when a later one is refused", async () => {
    const consoleError = muteRejectionLog()
    const user = userEvent.setup()
    const { moves } = mountTree({ entry: "/probes/2" })
    await user.click(await findMove(DOWN))
    await waitFor(() => {
      expect(moves).toHaveLength(1)
    })
    moves[0].answer.resolve({ data: renumbered(PROBES, [3, 2]) })
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(
        "„A1” új helye: 2. a(z) 2 közül."
      )
    })
    await user.click(screen.getByRole("button", { name: UP }))
    await waitFor(() => {
      expect(moves).toHaveLength(2)
    })
    moves[1].answer.reject(REFUSAL)
    expect(await screen.findByTestId("notification")).toHaveTextContent(
      hu.errors["menu.max_depth"]
    )
    expect(screen.getByRole("status")).toBeEmptyDOMElement()
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 422 })],
    ])
  })

  it("on a refused move with a later one pending, put back the tree before the refused press, read nothing, and show the later answer", async () => {
    const consoleError = muteRejectionLog()
    const user = userEvent.setup()
    const { moves, reads, queryClient } = mountTree({ entry: "/probes/5" })
    await user.click(await findMove(UP))
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["A", "A1", "A2", "C", "B"])
    })
    await user.click(screen.getByRole("button", { name: UP }))
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["C", "A", "A1", "A2", "B"])
    })
    expect(moves).toHaveLength(1)
    const before = reads()
    moves[0].answer.reject(REFUSAL)
    // Back to the tree before the first press: the second press's move,
    // shown on top of the refused one, goes with it.
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["A", "A1", "A2", "B", "C"])
    })
    expect(queryClient.getQueryData(treeQueryKey(RESOURCE))).toEqual(PROBES)
    expect(await screen.findByTestId("notification")).toHaveTextContent(
      hu.errors["menu.max_depth"]
    )
    // The second move is sent as it was pressed; its answer brings the
    // server's tree, so the refusal reads none.
    await waitFor(() => {
      expect(moves).toHaveLength(2)
    })
    expect(moves[1].params).toEqual({ id: 5, parentId: null, index: 0 })
    expect(reads()).toBe(before)
    const server = renumbered(PROBES, [5, 1, 4])
    moves[1].answer.resolve({ data: server })
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["C", "A", "A1", "A2", "B"])
    })
    expect(queryClient.getQueryData(treeQueryKey(RESOURCE))).toEqual(server)
    expect(reads()).toBe(before)
    expect(screen.getByRole("status")).toHaveTextContent(
      "„C” új helye: 1. a(z) 3 közül."
    )
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 422 })],
    ])
  })

  it("put a move back that failed without an envelope", async () => {
    const consoleError = muteRejectionLog()
    const user = userEvent.setup()
    const { moves } = mountTree({ entry: "/probes/2" })
    await user.click(await findMove(DOWN))
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["A", "A2", "A1", "B", "C"])
    })
    moves[0].answer.reject(new HttpError("errors.not_found", 404))
    await waitFor(async () => {
      expect(await shownOrder()).toEqual(["A", "A1", "A2", "B", "C"])
    })
    expect(await screen.findByTestId("notification")).toHaveTextContent(
      hu.errors.not_found
    )
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 404 })],
    ])
  })

  it.each([
    // A1 is first under A: nothing above it to go under.
    ["/probes/2", "A1", undefined, false, true],
    ["/probes/3", "A2", undefined, true, true],
    // Under A1 would be a third level.
    ["/probes/3", "A2", 2, false, true],
    // B goes under A, which already has items: A has no parent.
    ["/probes/4", "B", 2, true, false],
    ["/probes/1", "A", undefined, false, false],
  ] as const)(
    "at %s offer %s „Beljebb” and „Kijjebb” as the cap %s allows: %s and %s",
    async (entry, name, maxDepth, inEnabled, outEnabled) => {
      mountTree({ entry, maxDepth })
      const moveIn = await findMove(IN)
      const out = await findMove(OUT)
      expect(within(nodeItem(name)).getByRole("button", { name: IN })).toBe(
        moveIn
      )
      expect(moveIn.hasAttribute("disabled")).toBe(!inEnabled)
      expect(out.hasAttribute("disabled")).toBe(!outEnabled)
      expect(moveIn).toHaveAttribute(
        "title",
        hu.tree.move_in_help.replace("%{name}", name)
      )
      expect(out).toHaveAttribute(
        "title",
        hu.tree.move_out_help.replace("%{name}", name)
      )
    }
  )

  it("take a node under the sibling above it with „Beljebb”, keep the focus on the remounted buttons, and name the new parent", async () => {
    const user = userEvent.setup()
    const { moves } = mountTree({ entry: "/probes/4", maxDepth: 2 })
    const moveIn = await findMove(IN)
    moveIn.focus()
    await user.keyboard("{Enter}")
    // Shown under A at once, last among its items.
    await waitFor(() => {
      expect(
        within(nodeItem("A")).getByRole("link", { name: "B" })
      ).toBeInTheDocument()
    })
    expect(await shownOrder()).toEqual(["A", "A1", "A2", "B", "C"])
    expect(moves.map(({ params }) => params)).toEqual([
      { id: 4, parentId: 1, index: 2 },
    ])
    // Its node was mounted anew under A, where it cannot go in any further
    // under the cap: the focus goes to the first button that is enabled.
    expect(await findMove(IN)).toBeDisabled()
    await waitFor(() => {
      expect(screen.getByRole("button", { name: UP })).toHaveFocus()
    })
    const server = [
      probe(1, null, 0, "A"),
      probe(2, 1, 0, "A1"),
      probe(3, 1, 1, "A2"),
      probe(4, 1, 2, "B"),
      probe(5, null, 1, "C"),
    ]
    moves[0].answer.resolve({ data: server })
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(
        "„B” új helye: „A” alatt 3. a(z) 3 közül."
      )
    })
  })

  it("take a node out after its parent with „Kijjebb” and say that it is on the top level", async () => {
    const user = userEvent.setup()
    const { moves } = mountTree({ entry: "/probes/3", maxDepth: 2 })
    await user.click(await findMove(OUT))
    await waitFor(() => {
      expect(
        within(nodeItem("A")).queryByRole("link", { name: "A2" })
      ).toBeNull()
    })
    expect(await shownOrder()).toEqual(["A", "A1", "A2", "B", "C"])
    expect(moves.map(({ params }) => params)).toEqual([
      { id: 3, parentId: null, index: 1 },
    ])
    // On the top level it has no parent to leave: the focus goes to „Fel”.
    expect(await findMove(OUT)).toBeDisabled()
    await waitFor(() => {
      expect(screen.getByRole("button", { name: UP })).toHaveFocus()
    })
    moves[0].answer.resolve({
      data: [
        probe(1, null, 0, "A"),
        probe(2, 1, 0, "A1"),
        probe(3, null, 1, "A2"),
        probe(4, null, 2, "B"),
        probe(5, null, 3, "C"),
      ],
    })
    await waitFor(() => {
      expect(screen.getByRole("status")).toHaveTextContent(
        "„A2” új helye: a felső szinten 2. a(z) 4 közül."
      )
    })
  })

  it("give the focus to the first enabled button after „Beljebb”, and send the next press from where the last one left the node", async () => {
    const user = userEvent.setup()
    const { moves } = mountTree({
      entry: "/probes/5",
      records: [
        probe(1, null, 0, "A"),
        probe(4, null, 1, "B"),
        probe(5, null, 2, "C"),
      ],
    })
    const moveIn = await findMove(IN)
    moveIn.focus()
    await user.keyboard("{Enter}")
    await waitFor(() => {
      expect(
        within(nodeItem("B")).getByRole("link", { name: "C" })
      ).toBeInTheDocument()
    })
    // C is alone under B: no item above it to go under and no sibling to
    // pass, so the focus goes to „Kijjebb”, which takes it back out.
    await waitFor(() => {
      expect(screen.getByRole("button", { name: OUT })).toHaveFocus()
    })
    await user.keyboard("{Enter}")
    await waitFor(() => {
      expect(
        within(nodeItem("B")).queryByRole("link", { name: "C" })
      ).toBeNull()
    })
    moves[0].answer.resolve({
      data: [
        probe(1, null, 0, "A"),
        probe(4, null, 1, "B"),
        probe(5, 4, 0, "C"),
      ],
    })
    await waitFor(() => {
      expect(moves).toHaveLength(2)
    })
    expect(moves.map(({ params }) => params)).toEqual([
      { id: 5, parentId: 4, index: 0 },
      { id: 5, parentId: null, index: 2 },
    ])
  })

  it("put a refused move to another parent back under its old parent, with the refusal in Hungarian", async () => {
    const consoleError = muteRejectionLog()
    const user = userEvent.setup()
    const { moves } = mountTree({ entry: "/probes/4", maxDepth: 2 })
    await user.click(await findMove(IN))
    await waitFor(() => {
      expect(
        within(nodeItem("A")).getByRole("link", { name: "B" })
      ).toBeInTheDocument()
    })
    moves[0].answer.reject(REFUSAL)
    await waitFor(() => {
      expect(
        within(nodeItem("A")).queryByRole("link", { name: "B" })
      ).toBeNull()
    })
    expect(await screen.findByTestId("notification")).toHaveTextContent(
      hu.errors["menu.max_depth"]
    )
    expect(screen.getByRole("status")).toBeEmptyDOMElement()
    expect(consoleError.mock.calls).toEqual([
      [expect.objectContaining({ status: 422 })],
    ])
  })
})
