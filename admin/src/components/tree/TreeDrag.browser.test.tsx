/**
 * The drag and drop of the generic tree screen (`./use-tree-drag.ts`,
 * `./TreeDragParts.tsx`, ADR 0018 §3.4) under the mouse of real browsers:
 * a drag is the browser's own, which jsdom does not have, and the place under
 * the pointer is a matter of the layout. The last tests measure that layout:
 * the selected node's row, which holds the most buttons, beside the handle.
 * `TreeWithDetails` runs over an invented resource, `probes`, and a data
 * provider whose reads and moves the test answers when it chooses.
 *
 * What a place means and which rule refuses it is tested in
 * `./tree-drop.test.ts`, the move after the drop in `./MoveButtons.test.tsx`,
 * and the menu against the server in `e2e/menu-items.spec.ts`.
 */
import { QueryClient } from "@tanstack/react-query"
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import {
  CoreAdminContext,
  ResourceDefinitionContextProvider,
  TestMemoryRouter,
  testDataProvider,
} from "ra-core"
import { Route, Routes, useLocation } from "react-router-dom"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { commands, page, userEvent } from "vitest/browser"

import { refusalError } from "@/api/error-envelope"
import type { TreeMoveParams } from "@/data-provider/tree-methods"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import "@/index.css"
import { accessChecksAnswered } from "@/test/access-checks"

import type { TreeRecord } from "./tree-model"
import { moveInTree } from "./tree-moves"
import { treeQueryKey } from "./tree-queries"
import {
  TreeWithDetails,
  type TreeWithDetailsMessages,
} from "./TreeWithDetails"
import { OPEN_DELAY_MS } from "./use-tree-drag"

declare module "vitest/browser" {
  interface BrowserCommands {
    /** `mouse` of `vitest.browser.config.ts`. */
    mouse: (
      step: "move" | "down" | "up",
      x?: number,
      y?: number
    ) => Promise<void>
  }
}

/** The probe resource; no screen of backend3 registers it. */
const RESOURCE = "probes"

/** How long a test may take, in ms: a loaded machine is slow with a mouse. */
const TIMEOUT = 60_000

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

/** A with A1, A2 and A3 in it, B with B1, and C, which is empty. */
const PROBES: readonly Probe[] = [
  probe(1, null, 0, "A"),
  probe(11, 1, 0, "A1"),
  probe(12, 1, 1, "A2"),
  probe(13, 1, 2, "A3"),
  probe(2, null, 1, "B"),
  probe(21, 2, 0, "B1"),
  probe(3, null, 2, "C"),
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

/** The edit form's stand-in: an input, which nothing saves. */
function ProbeForm() {
  return <input aria-label="Szöveg" defaultValue="eredeti szöveg" />
}

/** Shows the address, for a click on a node's link. */
function Address() {
  return <p data-testid="address">{useLocation().pathname}</p>
}

/** A move that waits for the test's answer. */
interface HeldMove {
  readonly params: TreeMoveParams
  readonly resolve: (answer: { data: Probe[] }) => void
  readonly reject: (error: unknown) => void
}

/** The moves that the test under way has asked, answered or not. */
const asked: HeldMove[] = []

/** Options of {@link mountTree}. */
interface MountOptions {
  /** The initial path. */
  readonly entry?: string
  /** What the access map allows. */
  readonly actions?: readonly string[]
  /** The tree's records at first. */
  readonly records?: readonly Probe[]
}

/**
 * Mounts the screen, capped at two levels, at `/probes/*`, and waits until
 * its access questions are answered.
 *
 * @param options - see {@link MountOptions}.
 * @returns the moves asked so far; `readAs`, which has the tree read again
 *   and answers with the given records; and `holdReads`, after which no read
 *   of the tree is answered any more.
 */
async function mountTree({
  entry = "/probes",
  actions = ["list", "create", "edit"],
  records: atFirst = PROBES,
}: MountOptions = {}) {
  let records = atFirst
  let held = false
  const moves: HeldMove[] = []
  const queryClient = new QueryClient()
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
        dataProvider={testDataProvider({
          getTree: () =>
            held
              ? new Promise(() => undefined)
              : Promise.resolve({ data: [...records] }),
          moveInTree: (_resource: string, params: TreeMoveParams) =>
            new Promise((resolve, reject) => {
              const move = { params, resolve, reject }
              moves.push(move)
              asked.push(move)
            }),
        })}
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
                  maxDepth={2}
                  messages={MESSAGES}
                  nodeName={(record) => record.name}
                  create={ProbeForm}
                  edit={ProbeForm}
                />
              }
            />
          </Routes>
          <Address />
        </ResourceDefinitionContextProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  await screen.findByRole("navigation")
  await accessChecksAnswered(queryClient)
  if (actions.includes("edit")) {
    await waitFor(() => {
      expect(handles()).not.toHaveLength(0)
    })
  }
  return {
    moves,
    readAs: async (next: readonly Probe[]) => {
      records = next
      await queryClient.invalidateQueries({ queryKey: treeQueryKey(RESOURCE) })
    },
    holdReads: () => {
      held = true
    },
  }
}

/**
 * The handles of the tree's nodes.
 *
 * @returns the elements that a drag can start on, but for links.
 */
const handles = () => [
  ...document.querySelectorAll<HTMLElement>('nav [draggable="true"]'),
]

/**
 * The names of the tree's nodes in the order the tree shows them, each with
 * its parent's before it.
 *
 * @returns the names, such as `A/A1`.
 */
function shown(): string[] {
  return [...document.querySelectorAll<HTMLElement>("[data-tree-row]")].map(
    (row) => {
      const above = row
        .closest("ul")
        ?.closest("li")
        ?.querySelector("[data-tree-row] a")
      const name = row.querySelector("a")?.textContent ?? ""
      return above ? `${above.textContent}/${name}` : name
    }
  )
}

const ORDER = ["A", "A/A1", "A/A2", "A/A3", "B", "B/B1", "C"]

/**
 * A node's row.
 *
 * @param name - the node's name.
 * @returns the element that holds its handle, link and buttons.
 */
function rowOf(name: string): HTMLElement {
  const row = screen
    .getByRole("link", { name })
    .closest<HTMLElement>("[data-tree-row]")
  if (row === null) {
    throw new Error(`no row ${name}`)
  }
  return row
}

/** Where on a row the pointer goes: near its edges, or its middle. */
const SHARES = { upper: 0.1, middle: 0.5, lower: 0.9 } as const

/**
 * Moves the mouse over a row.
 *
 * @param name - the node's name.
 * @param part - which part of the row.
 */
async function over(name: string, part: keyof typeof SHARES) {
  const { left, top, width, height } = rowOf(name).getBoundingClientRect()
  await commands.mouse("move", left + width / 2, top + height * SHARES[part])
}

/**
 * Grabs a node by its handle and waits until the tree shows it as held.
 *
 * @param name - the node's name.
 */
async function grab(name: string) {
  const handle = rowOf(name).querySelector('[draggable="true"]')
  if (handle === null) {
    throw new Error(`no handle on ${name}`)
  }
  const { left, top, width, height } = handle.getBoundingClientRect()
  const [x, y] = [left + width / 2, top + height / 2]
  await commands.mouse("move", x, y)
  await commands.mouse("down")
  // The browser starts a drag once the pressed mouse has moved a little.
  await commands.mouse("move", x + 4, y + 8)
  await waitFor(() => {
    expect(rowOf(name)).toHaveClass("opacity-50")
  })
}

/** Lets the mouse go. */
const release = () => commands.mouse("up")

/**
 * The mark that the tree shows.
 *
 * @returns its place, the name of its row (the empty text below the last
 *   one) and whether it is refused; `null` for no mark.
 */
function mark() {
  const line = document.querySelector<HTMLElement>("[data-drop-mark]")
  return line === null
    ? null
    : [
        line.dataset.dropMark,
        line.closest("[data-tree-row]")?.querySelector("a")?.textContent ?? "",
        line.dataset.dropRefused === "true" ? "refused" : "taken",
      ]
}

/**
 * Waits for a mark.
 *
 * @param expected - see {@link mark}.
 */
const expectMark = (expected: ReturnType<typeof mark>) =>
  waitFor(() => {
    expect(mark()).toEqual(expected)
  })

/** Waits until nothing is held or marked any more. */
const expectNothingHeld = () =>
  waitFor(() => {
    expect(mark()).toBeNull()
    expect(document.querySelector("nav .opacity-50")).toBeNull()
  })

/**
 * The tree that the server answers to a move, by the shared rules.
 *
 * @param records - the tree before it.
 * @param params - the move.
 * @returns the tree after it.
 */
function served(records: readonly Probe[], params: TreeMoveParams): Probe[] {
  const { id, parentId, index } = params
  return moveInTree(records, id, parentId, index, 2) ?? []
}

beforeEach(async () => {
  // Wide enough for the form beside the tree.
  await page.viewport(1280, 900)
  await commands.mouse("move", 1200, 850)
})

afterEach(async () => {
  // A drag that a failed test left would go on in the next one.
  await release()
  // So would a move without an answer: once its page has gone, react-query
  // asks without a pause whether it may forget it, which floods the clock of
  // a test that moves the time on by itself.
  cleanup()
  for (const { resolve } of asked.splice(0)) {
    resolve({ data: [] })
  }
})

describe("a node dragged by its handle", () => {
  it(
    "goes down in its own list: marked, shown and asked for at the drop, and told after the server's answer",
    async () => {
      const { moves } = await mountTree()
      expect(shown()).toEqual(ORDER)
      await grab("A1")
      await over("A2", "lower")
      await expectMark(["after", "A2", "taken"])
      await over("A3", "upper")
      await expectMark(["before", "A3", "taken"])
      // Nothing is asked while the node is held.
      expect(moves).toHaveLength(0)
      expect(shown()).toEqual(ORDER)
      await release()
      const after = ["A", "A/A2", "A/A1", "A/A3", "B", "B/B1", "C"]
      await waitFor(() => {
        expect(shown()).toEqual(after)
      })
      // Counted without A1 itself: 1, not 2.
      await waitFor(() => {
        expect(moves.map(({ params }) => params)).toEqual([
          { id: 11, parentId: 1, index: 1 },
        ])
      })
      await expectNothingHeld()
      expect(screen.getByRole("status")).toBeEmptyDOMElement()
      moves[0].resolve({ data: served(PROBES, moves[0].params) })
      await waitFor(() => {
        expect(screen.getByRole("status").textContent).toBe(
          "„A1” új helye: 2. a(z) 3 közül."
        )
      })
      expect(shown()).toEqual(after)
    },
    TIMEOUT
  )

  it.each([
    ["up in its own list", "A3", "A1", "upper", ["before", "A1"], [1, 0]],
    [
      "to the end of its own list",
      "A1",
      "A3",
      "lower",
      ["after", "A3"],
      [1, 2],
    ],
    ["beside a node of another", "A1", "B1", "upper", ["before", "B1"], [2, 0]],
    ["into another node", "A1", "B", "middle", ["inside", "B"], [2, 1]],
    ["into an empty one", "A1", "C", "middle", ["inside", "C"], [3, 0]],
    ["to the top level", "A1", "B", "upper", ["before", "B"], [null, 1]],
    // Just below an open node is its list, not its next sibling.
    ["below an open node", "A1", "B", "lower", ["before", "B1"], [2, 0]],
  ] as const)(
    "goes %s",
    async (_name, held, target, part, [zone, row], [parentId, index]) => {
      const { moves } = await mountTree()
      await grab(held)
      await over(target, part)
      await expectMark([zone, row, "taken"])
      await release()
      await waitFor(() => {
        expect(moves.map(({ params }) => params)).toEqual([
          { id: held === "A1" ? 11 : 13, parentId, index },
        ])
      })
      const server = served(PROBES, moves[0].params)
      moves[0].resolve({ data: server })
      await waitFor(() => {
        expect(screen.getByRole("status").textContent).toContain(held)
      })
      await expectNothingHeld()
    },
    TIMEOUT
  )

  it(
    "goes last on the top level below the last node, with everything in it",
    async () => {
      const { moves } = await mountTree()
      await grab("A")
      const { left, bottom } = rowOf("C").getBoundingClientRect()
      await commands.mouse("move", left + 20, bottom + 12)
      await expectMark(["end", "", "taken"])
      await release()
      await waitFor(() => {
        expect(shown()).toEqual(["B", "B/B1", "C", "A", "A/A1", "A/A2", "A/A3"])
      })
      expect(moves.map(({ params }) => params)).toEqual([
        { id: 1, parentId: null, index: 2 },
      ])
    },
    TIMEOUT
  )

  it.each([
    ["into another, over the depth cap", "A", "B", "middle", ["inside", "B"]],
    ["beside a node of the second level", "A", "B1", "upper", ["before", "B1"]],
    ["into itself", "A", "A", "middle", ["inside", "A"]],
    ["beside one of its own", "A", "A2", "lower", ["after", "A2"]],
  ] as const)(
    "is refused %s: marked so while the pointer is there, and nothing is asked",
    async (_name, held, target, part, [zone, row]) => {
      const { moves } = await mountTree()
      const effects: string[] = []
      const watch = (event: DragEvent) => {
        effects.push(event.dataTransfer?.dropEffect ?? "")
      }
      // On the page's root: after the tree's own listener.
      document.documentElement.addEventListener("dragover", watch)
      const drops = vi.fn()
      window.addEventListener("drop", drops, { capture: true })
      await grab(held)
      await over(target, part)
      await expectMark([zone, row, "refused"])
      // The browser shows its „not allowed” cursor.
      await waitFor(() => {
        expect(effects.at(-1)).toBe("none")
      })
      await release()
      document.documentElement.removeEventListener("dragover", watch)
      window.removeEventListener("drop", drops, { capture: true })
      await expectNothingHeld()
      expect(drops).not.toHaveBeenCalled()
      expect(moves).toHaveLength(0)
      expect(shown()).toEqual(ORDER)
    },
    TIMEOUT
  )

  it(
    "asks nothing at its own place, which has no mark",
    async () => {
      const { moves } = await mountTree()
      await grab("A2")
      await over("A3", "lower")
      await expectMark(["after", "A3", "taken"])
      await over("A3", "upper")
      await expectMark(null)
      expect(rowOf("A2")).toHaveClass("opacity-50")
      await release()
      await expectNothingHeld()
      expect(moves).toHaveLength(0)
      expect(shown()).toEqual(ORDER)
    },
    TIMEOUT
  )

  it(
    "opens a closed node that the pointer rests in, which stays open",
    async () => {
      const { moves } = await mountTree()
      const toggle = screen.getByRole("button", {
        name: hu.tree.toggle.replace("%{name}", "B"),
      })
      await userEvent.click(toggle)
      expect(toggle).toHaveAttribute("aria-expanded", "false")
      await grab("A1")
      await over("B", "middle")
      await expectMark(["inside", "B", "taken"])
      await waitFor(() => {
        expect(toggle).toHaveAttribute("aria-expanded", "true")
      })
      await over("B1", "lower")
      await expectMark(["after", "B1", "taken"])
      await release()
      await waitFor(() => {
        expect(moves.map(({ params }) => params)).toEqual([
          { id: 11, parentId: 2, index: 1 },
        ])
      })
      expect(toggle).toHaveAttribute("aria-expanded", "true")
    },
    TIMEOUT
  )

  it(
    "leaves a closed node closed where the drop would be refused, however long the pointer rests",
    async () => {
      await mountTree()
      const toggle = screen.getByRole("button", {
        name: hu.tree.toggle.replace("%{name}", "B"),
      })
      await userEvent.click(toggle)
      // The page's own clock for timeouts, which also runs by itself: the
      // delay passes when the test says so.
      vi.useFakeTimers({
        toFake: ["setTimeout", "clearTimeout"],
        shouldAdvanceTime: true,
      })
      try {
        /** Rests inside B until the delay has passed three times. */
        const rest = async () => {
          for (let time = 0; time < 3; time += 1) {
            await over("B", "middle")
            await vi.advanceTimersByTimeAsync(OPEN_DELAY_MS)
          }
        }
        // A has nodes of its own: in B, they would be on a third level.
        await grab("A")
        await over("B", "middle")
        await expectMark(["inside", "B", "refused"])
        await rest()
        expect(mark()).toEqual(["inside", "B", "refused"])
        expect(toggle).toHaveAttribute("aria-expanded", "false")
        await release()
        await expectNothingHeld()
        // The same rest opens it for a node that it takes.
        await grab("A1")
        await over("B", "middle")
        await expectMark(["inside", "B", "taken"])
        await rest()
        expect(toggle).toHaveAttribute("aria-expanded", "true")
      } finally {
        vi.useRealTimers()
      }
    },
    TIMEOUT
  )
})

describe("an interrupted drag", () => {
  it(
    "ends with Escape: nothing is asked, and the next drag works",
    async () => {
      const { moves } = await mountTree()
      await grab("A1")
      await over("B", "middle")
      await expectMark(["inside", "B", "taken"])
      await userEvent.keyboard("{Escape}")
      await expectNothingHeld()
      await release()
      expect(moves).toHaveLength(0)
      expect(shown()).toEqual(ORDER)
      await grab("A1")
      await over("C", "middle")
      await expectMark(["inside", "C", "taken"])
      await release()
      await waitFor(() => {
        expect(moves).toHaveLength(1)
      })
    },
    TIMEOUT
  )

  it(
    "does nothing when it is dropped beside the tree",
    async () => {
      const { moves } = await mountTree()
      await grab("A1")
      await over("B", "middle")
      await expectMark(["inside", "B", "taken"])
      await commands.mouse("move", 1200, 850)
      await expectMark(null)
      expect(rowOf("A1")).toHaveClass("opacity-50")
      await release()
      await expectNothingHeld()
      expect(moves).toHaveLength(0)
    },
    TIMEOUT
  )

  it(
    "goes on over a new read of the tree, and counts the drop in it",
    async () => {
      const { moves, readAs } = await mountTree()
      await grab("A1")
      await over("A3", "lower")
      await expectMark(["after", "A3", "taken"])
      // Another editor's A0 comes first, and A2 has gone.
      const next = [
        probe(1, null, 0, "A"),
        probe(10, 1, 0, "A0"),
        probe(11, 1, 1, "A1"),
        probe(13, 1, 2, "A3"),
        probe(2, null, 1, "B"),
        probe(3, null, 2, "C"),
      ]
      await readAs(next)
      await waitFor(() => {
        expect(shown()).toEqual(["A", "A/A0", "A/A1", "A/A3", "B", "C"])
      })
      expect(rowOf("A1")).toHaveClass("opacity-50")
      await over("A0", "upper")
      await expectMark(["before", "A0", "taken"])
      await release()
      await waitFor(() => {
        expect(moves.map(({ params }) => params)).toEqual([
          { id: 11, parentId: 1, index: 0 },
        ])
      })
    },
    TIMEOUT
  )

  it(
    "does nothing once the held node has left the tree",
    async () => {
      const { moves, readAs } = await mountTree()
      await grab("A1")
      await over("B", "middle")
      await expectMark(["inside", "B", "taken"])
      await readAs(PROBES.filter(({ id }) => id !== 11))
      await waitFor(() => {
        expect(shown()).not.toContain("A/A1")
      })
      await expectMark(null)
      await over("C", "middle")
      await release()
      expect(moves).toHaveLength(0)
      // The browser sends no `dragend` for a handle that has gone: the drag
      // is over once the mouse moves by itself again, as it does on its way
      // to the next handle.
      for (let step = 0; step < 15; step += 1) {
        await commands.mouse("move", 1000 - step * 20, 700 - step * 10)
      }
      await grab("A2")
      await over("C", "middle")
      await expectMark(["inside", "C", "taken"])
      await release()
      await waitFor(() => {
        expect(moves.map(({ params }) => params)).toEqual([
          { id: 12, parentId: 3, index: 0 },
        ])
      })
    },
    TIMEOUT
  )

  it(
    "goes on when the held node comes to sit under another parent meanwhile",
    async () => {
      const { moves, readAs } = await mountTree()
      await grab("A1")
      const next = served(PROBES, { id: 11, parentId: 2, index: 0 })
      await readAs(next)
      await waitFor(() => {
        expect(shown()).toContain("B/A1")
      })
      await over("C", "middle")
      await expectMark(["inside", "C", "taken"])
      await release()
      await waitFor(() => {
        expect(moves.map(({ params }) => params)).toEqual([
          { id: 11, parentId: 3, index: 0 },
        ])
      })
      await expectNothingHeld()
    },
    TIMEOUT
  )

  it(
    "counts the drop in the tree of the moment when the marked node has come to sit under another parent",
    async () => {
      const { moves, readAs } = await mountTree()
      await grab("A1")
      await over("B1", "lower")
      await expectMark(["after", "B1", "taken"])
      // C before B, and B1 in it, on the same spot as before.
      await readAs([
        ...PROBES.filter(({ parent_id }) => parent_id === 1),
        probe(1, null, 0, "A"),
        probe(3, null, 1, "C"),
        probe(21, 3, 0, "B1"),
        probe(2, null, 2, "B"),
      ])
      await waitFor(() => {
        expect(shown()).toEqual(["A", "A/A1", "A/A2", "A/A3", "C", "C/B1", "B"])
      })
      // The pointer rests, but the row under it is a new element, which
      // Playwright's WebKit takes a drop on only after another move.
      await over("B1", "lower")
      await expectMark(["after", "B1", "taken"])
      await release()
      await waitFor(() => {
        expect(moves.map(({ params }) => params)).toEqual([
          { id: 11, parentId: 3, index: 1 },
        ])
      })
    },
    TIMEOUT
  )

  it(
    "waits behind a move of the buttons that is still under way, and is put back when the server refuses it",
    async () => {
      const { moves, holdReads } = await mountTree({ entry: "/probes/11" })
      await userEvent.click(
        await screen.findByRole("button", { name: hu.tree.move_down })
      )
      await waitFor(() => {
        expect(shown()).toEqual(["A", "A/A2", "A/A1", "A/A3", "B", "B/B1", "C"])
      })
      await grab("A3")
      await over("A2", "upper")
      await expectMark(["before", "A2", "taken"])
      await release()
      const both = ["A", "A/A3", "A/A2", "A/A1", "B", "B/B1", "C"]
      await waitFor(() => {
        expect(shown()).toEqual(both)
      })
      // The second request waits for the answer to the first.
      expect(moves.map(({ params }) => params)).toEqual([
        { id: 11, parentId: 1, index: 1 },
      ])
      const first = served(PROBES, moves[0].params)
      moves[0].resolve({ data: first })
      await waitFor(() => {
        expect(moves).toHaveLength(2)
      })
      expect(moves[1].params).toEqual({ id: 13, parentId: 1, index: 0 })
      expect(shown()).toEqual(both)
      const consoleError = vi
        .spyOn(console, "error")
        .mockImplementation(() => undefined)
      // The read after a refusal would also bring the tree back.
      holdReads()
      moves[1].reject(
        refusalError(404, { error: "not_found", description: "", params: {} })
      )
      await waitFor(() => {
        expect(shown()).toEqual(["A", "A/A2", "A/A1", "A/A3", "B", "B/B1", "C"])
      })
      expect(consoleError).toHaveBeenCalledTimes(1)
      expect(screen.getByRole("status")).toBeEmptyDOMElement()
    },
    TIMEOUT
  )
})

describe("around the handles", () => {
  it(
    "a click on a name opens the node, and what was typed in its form stays after a drop",
    async () => {
      const { moves } = await mountTree()
      await userEvent.click(screen.getByRole("link", { name: "B" }))
      await waitFor(() => {
        expect(screen.getByTestId("address").textContent).toBe("/probes/2")
      })
      const input = page.getByRole("textbox", { name: "Szöveg" })
      await userEvent.fill(input, "begépelt szöveg")
      // The mouse still selects text there, and drags nothing.
      const { left, top, height } = input.element().getBoundingClientRect()
      await commands.mouse("move", left + 3, top + height / 2)
      await commands.mouse("down")
      await commands.mouse("move", left + 60, top + height / 2)
      await release()
      const field = input.element() as HTMLInputElement
      expect(field.selectionEnd).toBeGreaterThan(field.selectionStart ?? 0)
      expect(mark()).toBeNull()

      await grab("A1")
      await over("B", "middle")
      await expectMark(["inside", "B", "taken"])
      await release()
      await waitFor(() => {
        expect(moves).toHaveLength(1)
      })
      moves[0].resolve({ data: served(PROBES, moves[0].params) })
      await waitFor(() => {
        expect(screen.getByRole("status").textContent).toContain("A1")
      })
      expect(field.isConnected).toBe(true)
      expect(field.value).toBe("begépelt szöveg")
      expect(screen.getByTestId("address").textContent).toBe("/probes/2")
    },
    TIMEOUT
  )

  it(
    "a name dragged by its link is the browser's own drag of a link, which the tree leaves alone, also after a drag of its own",
    async () => {
      const { moves } = await mountTree()
      await grab("A1")
      await over("B", "middle")
      await expectMark(["inside", "B", "taken"])
      await userEvent.keyboard("{Escape}")
      await expectNothingHeld()
      await release()

      const link = screen.getByRole("link", { name: "A1" })
      const types = vi.fn()
      window.addEventListener(
        "dragstart",
        (event) => types(event.dataTransfer?.types.includes("text/uri-list")),
        { once: true }
      )
      // What a drop would do is said by a target around the tree, and read
      // after the tree's own listener.
      const effects: (string | undefined)[] = []
      const allow = ({ dataTransfer }: DragEvent) => {
        if (dataTransfer !== null) {
          dataTransfer.dropEffect = "link"
        }
      }
      const watch = ({ dataTransfer, target }: DragEvent) => {
        if (target instanceof Element && target.closest("nav") !== null) {
          effects.push(dataTransfer?.dropEffect)
        }
      }
      window.addEventListener("dragover", allow, { capture: true })
      document.documentElement.addEventListener("dragover", watch)
      try {
        const { left, top, width, height } = link.getBoundingClientRect()
        await commands.mouse("move", left + width / 2, top + height / 2)
        await commands.mouse("down")
        await commands.mouse("move", left + width / 2, top + height / 2 + 8)
        await over("B", "middle")
        await waitFor(() => {
          expect(types).toHaveBeenCalledWith(true)
          expect(effects).not.toHaveLength(0)
        })
        expect(new Set(effects)).toEqual(new Set(["link"]))
        expect(mark()).toBeNull()
        await release()
      } finally {
        window.removeEventListener("dragover", allow, { capture: true })
        document.documentElement.removeEventListener("dragover", watch)
      }
      expect(moves).toHaveLength(0)
    },
    TIMEOUT
  )

  it(
    "an account that may not edit sees no handle, and drags nothing",
    async () => {
      const { moves } = await mountTree({ actions: ["list", "create"] })
      expect(shown()).toEqual(ORDER)
      expect(handles()).toHaveLength(0)
      const row = rowOf("A1").getBoundingClientRect()
      await commands.mouse("move", row.left + 4, row.top + 12)
      await commands.mouse("down")
      await over("B", "middle")
      expect(mark()).toBeNull()
      await release()
      expect(moves).toHaveLength(0)
    },
    TIMEOUT
  )

  it(
    "the handles are no stop of the keyboard and say nothing to a screen reader",
    async () => {
      await mountTree()
      expect(handles()).toHaveLength(PROBES.length)
      for (const handle of handles()) {
        expect(handle.tabIndex).toBe(-1)
        expect(handle.getAttribute("aria-hidden")).toBe("true")
      }
      const nav = within(screen.getByRole("navigation"))
      nav.getByRole("link", { name: "A1" }).focus()
      await userEvent.keyboard("{Tab}")
      expect(document.activeElement).toBe(nav.getByRole("link", { name: "A2" }))
    },
    TIMEOUT
  )
})

describe("the selected node's row", () => {
  /** A name of 40 characters, the longest that the tree shows whole. */
  const LONG = "Tanulmányi versenyek és eredmények 2026."
  const records = PROBES.map((each) =>
    each.id === 1 || each.id === 11 ? { ...each, name: LONG } : each
  )

  it.each([
    ["on the top level, beside the form", 1, 1280],
    ["in another node, beside the form", 11, 1280],
    ["on the top level, on a phone", 1, 360],
    ["in another node, on a phone", 11, 360],
    // Wide enough for the buttons beside the name, which would then wrap.
    ["on the top level, on a phone held sideways", 1, 640],
  ] as const)(
    "%s, holds its buttons without taking room from the name",
    async (_place, id, width) => {
      await page.viewport(width, 900)
      await mountTree({ records })
      const row = document.querySelector<HTMLElement>(`[data-tree-row="${id}"]`)
      const link = row?.querySelector("a")
      if (!row || !link?.parentElement) {
        throw new Error(`no row ${id}`)
      }
      const nameRoom = link.parentElement
      const before = {
        room: nameRoom.getBoundingClientRect().width,
        height: row.getBoundingClientRect().height,
      }
      await userEvent.click(link)
      const { move_up, move_down, move_in, move_out } = hu.tree
      await waitFor(() => {
        for (const name of [move_up, move_down, move_in, move_out]) {
          within(row).getByRole("button", { name })
        }
      })
      const outer = row.getBoundingClientRect()
      const controls = [...row.querySelectorAll("a, button")]
      // The name and the four; on the top level also the button that closes
      // the node, and the new child's.
      expect(controls).toHaveLength(id === 1 ? 7 : 5)
      for (const control of controls) {
        const { left, right, top, bottom } = control.getBoundingClientRect()
        expect(left).toBeGreaterThanOrEqual(outer.left)
        expect(right).toBeLessThanOrEqual(outer.right)
        expect(top).toBeGreaterThanOrEqual(outer.top)
        expect(bottom).toBeLessThanOrEqual(outer.bottom)
      }
      expect(nameRoom.getBoundingClientRect().width).toBe(before.room)
      expect(outer.height).toBeLessThan(3 * before.height)
    },
    TIMEOUT
  )
})
