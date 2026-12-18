/**
 * The generic tree component (`./Tree.tsx`, ADR 0018 §3.4) on its own, with
 * invented records: the nested lists and their order, the disclosure
 * buttons with their ARIA state, the ids of the lists, which follow the
 * records and not their places, expand and collapse per node, a small tree
 * fully expanded and a large one open only on the way to the selected node,
 * a selection that opens the way to it, also when its node arrives after
 * it, and the depth cap that it reports to the screen's buttons. The screen
 * around it is tested in `./TreeWithDetails.test.tsx`, and the menu's in
 * `src/resources/menu-items/MenuTree.test.tsx`.
 */
import { render, screen, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { I18nContextProvider, type Identifier } from "ra-core"
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { SMALL_TREE_NODES, Tree, type TreeNodeState } from "./Tree"
import type { TreeRecord } from "./tree-model"

/** A test record: a tree record with a name. */
interface Item extends TreeRecord {
  readonly name: string
}

/** Two groups, one with two items, and a third level under one of them. */
const ITEMS: readonly Item[] = [
  { id: 4, parent_id: 1, position: 1, name: "Iskolatörténet" },
  { id: 1, parent_id: null, position: 0, name: "Rólunk" },
  { id: 3, parent_id: 1, position: 0, name: "Csengetési rend" },
  { id: 2, parent_id: null, position: 1, name: "Tanulóknak" },
  { id: 5, parent_id: 4, position: 0, name: "Évkönyvek" },
]

/**
 * The toggle's accessible name for a node.
 *
 * @param name - the node's name.
 * @returns the label of `tree.toggle`.
 */
const toggleName = (name: string) => hu.tree.toggle.replace("%{name}", name)

/**
 * Renders the tree with each node's name as its content and, for a node
 * under the cap, a button that names its depth.
 *
 * @param props - the records, the cap and the selection.
 * @returns `select`, which renders the same tree again with another
 *   selection, and `show`, which renders it with other records and a
 *   selection, as a new read of the records does.
 */
function renderTree({
  records = ITEMS,
  maxDepth,
  selectedId,
}: {
  records?: readonly Item[]
  maxDepth?: number
  selectedId?: Identifier
} = {}) {
  const ui = (
    selected: Identifier | undefined,
    shown: readonly Item[] = records
  ) => (
    <Tree<Item>
      records={shown}
      maxDepth={maxDepth}
      selectedId={selected}
      label="Próbafa"
      nodeName={(item) => item.name}
      renderNode={({ node, selected: isSelected }: TreeNodeState<Item>) => (
        <span data-name data-selected={isSelected || undefined}>
          {node.record.name}
        </span>
      )}
      renderActions={({ node, canHaveChildren }: TreeNodeState<Item>) =>
        canHaveChildren ? (
          <button type="button">{`+${node.record.name}`}</button>
        ) : null
      }
    />
  )
  // The i18n context of renderHungarian (`src/test/render.tsx`), kept
  // around every rerender too: a missing key reaches console.error.
  const i18nProvider = createI18nProvider({ reportMissingKeys: true })
  const inContext = (id: Identifier | undefined, shown?: readonly Item[]) => (
    <I18nContextProvider value={i18nProvider}>
      {ui(id, shown)}
    </I18nContextProvider>
  )
  const { rerender } = render(inContext(selectedId))
  return {
    select: (id: Identifier | undefined) => rerender(inContext(id)),
    show: (shown: readonly Item[], id: Identifier | undefined) =>
      rerender(inContext(id, shown)),
  }
}

/**
 * Groups of one item each, top-level nodes from id 100 with their item from
 * id 200.
 *
 * @param count - how many groups.
 * @returns two records per group.
 */
const groupsOfOne = (count: number): Item[] =>
  Array.from({ length: count }, (_, i) => [
    {
      id: 100 + i,
      parent_id: null,
      position: i,
      name: `Csoport ${String(i)}`,
    },
    {
      id: 200 + i,
      parent_id: 100 + i,
      position: 0,
      name: `Elem ${String(i)}`,
    },
  ]).flat()

/**
 * The names shown in the landmark, in document order, visible or not.
 *
 * @returns the names.
 */
const shownNames = () =>
  [
    ...screen
      .getByRole("navigation", { name: "Próbafa" })
      .querySelectorAll("[data-name]"),
  ].map((span) => span.textContent)

describe("Tree", () => {
  it("nests the records in nested lists, each level in position order", () => {
    renderTree()
    const nav = screen.getByRole("navigation", { name: "Próbafa" })
    const top = within(nav).getAllByRole("list")[0]
    const items = [...top.children].map(
      (li) => li.querySelector("[data-name]")?.textContent
    )
    expect(items).toEqual(["Rólunk", "Tanulóknak"])
    expect(shownNames()).toEqual([
      "Rólunk",
      "Csengetési rend",
      "Iskolatörténet",
      "Évkönyvek",
      "Tanulóknak",
    ])
  })

  it("starts a small tree fully expanded, with a disclosure button on each node that has children", () => {
    renderTree()
    for (const name of ["Rólunk", "Iskolatörténet"]) {
      const toggle = screen.getByRole("button", { name: toggleName(name) })
      expect(toggle).toHaveAttribute("aria-expanded", "true")
      const group = document.getElementById(
        toggle.getAttribute("aria-controls") ?? ""
      )
      expect(group?.tagName).toBe("UL")
      expect(group).toBeVisible()
    }
    // A node without children has no button.
    expect(
      screen.queryByRole("button", { name: toggleName("Tanulóknak") })
    ).toBeNull()
    expect(screen.getByText("Évkönyvek")).toBeVisible()
  })

  it("collapses and expands one node at a time, keeping the list in the DOM", async () => {
    renderTree()
    const toggle = screen.getByRole("button", { name: toggleName("Rólunk") })
    await userEvent.click(toggle)
    expect(toggle).toHaveAttribute("aria-expanded", "false")
    const group = document.getElementById(
      toggle.getAttribute("aria-controls") ?? ""
    )
    expect(group).not.toBeVisible()
    expect(screen.getByText("Csengetési rend")).not.toBeVisible()
    expect(screen.getByText("Tanulóknak")).toBeVisible()
    await userEvent.click(toggle)
    expect(toggle).toHaveAttribute("aria-expanded", "true")
    expect(screen.getByText("Évkönyvek")).toBeVisible()
  })

  it("keeps the id of each node's list when a read drops a node before it", () => {
    // Three groups of one item each, as three tests that run beside each
    // other write them; the first one's test then moves its rows out of the
    // live ones, and the next read of the tree comes without them.
    const records = groupsOfOne(3)
    const { show } = renderTree({ records })
    const toggles = ["Csoport 1", "Csoport 2"].map((name) =>
      screen.getByRole("button", { name: toggleName(name) })
    )
    const ids = toggles.map((toggle) => toggle.getAttribute("aria-controls"))
    show(
      records.filter((item) => item.id !== 100 && item.id !== 200),
      undefined
    )
    expect(
      screen.queryByRole("button", { name: toggleName("Csoport 0") })
    ).toBeNull()
    // The id read before the read still names the same node's list, which
    // the node's button still controls; no other list took it.
    for (const [i, toggle] of toggles.entries()) {
      expect(toggle).toHaveAttribute("aria-controls", ids[i])
      const list = document.getElementById(ids[i] ?? "")
      expect(list?.tagName).toBe("UL")
      expect(
        [...(list?.querySelectorAll("[data-name]") ?? [])].map(
          (span) => span.textContent
        )
      ).toEqual([`Elem ${String(i + 1)}`])
    }
  })

  it("names each list with one id from a text id, also one with white space, which no other text id shares", () => {
    // `a b` would become `a_0020b` if `_` were kept as it is.
    renderTree({
      records: [
        { id: "a b", parent_id: null, position: 0, name: "Szóközös" },
        { id: "a b/1", parent_id: "a b", position: 0, name: "Szóközös eleme" },
        { id: "a_0020b", parent_id: null, position: 1, name: "Aláhúzásos" },
        {
          id: "a_0020b/1",
          parent_id: "a_0020b",
          position: 0,
          name: "Aláhúzásos eleme",
        },
      ],
    })
    const ids = ["Szóközös", "Aláhúzásos"].map((name) => {
      const id =
        screen
          .getByRole("button", { name: toggleName(name) })
          .getAttribute("aria-controls") ?? ""
      // One id: white space would make it a list of two.
      expect(id).toMatch(/^\S+$/)
      expect(
        [
          ...(document.getElementById(id)?.querySelectorAll("[data-name]") ??
            []),
        ].map((span) => span.textContent)
      ).toEqual([`${name} eleme`])
      return id
    })
    expect(new Set(ids).size).toBe(2)
  })

  it("starts a tree of exactly SMALL_TREE_NODES nodes fully expanded", () => {
    const records = groupsOfOne(SMALL_TREE_NODES / 2)
    expect(records).toHaveLength(SMALL_TREE_NODES)
    renderTree({ records })
    expect(
      screen.getByRole("button", { name: toggleName("Csoport 0") })
    ).toHaveAttribute("aria-expanded", "true")
    expect(
      screen.getByText(`Elem ${String(SMALL_TREE_NODES / 2 - 1)}`)
    ).toBeVisible()
  })

  it("starts a tree of one node more closed", () => {
    renderTree({
      records: [
        ...groupsOfOne(SMALL_TREE_NODES / 2),
        { id: 1, parent_id: null, position: 999, name: "Egy további" },
      ],
    })
    expect(
      screen.getByRole("button", { name: toggleName("Csoport 0") })
    ).toHaveAttribute("aria-expanded", "false")
    expect(screen.getByText("Elem 0")).not.toBeVisible()
  })

  it("starts a large tree closed but for the way to the selected node", () => {
    const groups = groupsOfOne(SMALL_TREE_NODES / 2)
    renderTree({ records: [...groups, ...ITEMS], selectedId: "5" })
    expect(
      screen.getByRole("button", { name: toggleName("Csoport 0") })
    ).toHaveAttribute("aria-expanded", "false")
    expect(screen.getByText("Elem 0")).not.toBeVisible()
    for (const name of ["Rólunk", "Iskolatörténet"]) {
      expect(
        screen.getByRole("button", { name: toggleName(name) })
      ).toHaveAttribute("aria-expanded", "true")
    }
    expect(screen.getByText("Évkönyvek")).toBeVisible()
  })

  it("marks the selected node, and opens the way to a node selected under a closed one", async () => {
    const { select } = renderTree({ selectedId: 3 })
    expect(screen.getByText("Csengetési rend")).toHaveAttribute(
      "data-selected",
      "true"
    )
    expect(document.querySelectorAll("[data-selected]")).toHaveLength(1)
    await userEvent.click(
      screen.getByRole("button", { name: toggleName("Iskolatörténet") })
    )
    await userEvent.click(
      screen.getByRole("button", { name: toggleName("Rólunk") })
    )
    expect(screen.getByText("Évkönyvek")).not.toBeVisible()
    // The address now names a node two levels down, as text.
    select("5")
    expect(screen.getByText("Évkönyvek")).toBeVisible()
    expect(screen.getByText("Évkönyvek")).toHaveAttribute(
      "data-selected",
      "true"
    )
    // A node closed by hand stays closed when the selection moves elsewhere.
    await userEvent.click(
      screen.getByRole("button", { name: toggleName("Rólunk") })
    )
    select(2)
    expect(screen.getByText("Évkönyvek")).not.toBeVisible()
    select(undefined)
    expect(document.querySelectorAll("[data-selected]")).toHaveLength(0)
    expect(screen.getByText("Évkönyvek")).not.toBeVisible()
  })

  it("opens the way to a selected node that arrives after its selection, under a node closed by hand", async () => {
    const { show } = renderTree({ selectedId: 3 })
    await userEvent.click(
      screen.getByRole("button", { name: toggleName("Rólunk") })
    )
    expect(screen.getByText("Csengetési rend")).not.toBeVisible()
    // The address names the new record before the tree is read again, as
    // after a create saved with „Mentés és szerkesztés”.
    show(ITEMS, 9)
    expect(screen.getByText("Csengetési rend")).not.toBeVisible()
    const read = [...ITEMS, { id: 9, parent_id: 1, position: 2, name: "Hírek" }]
    show(read, 9)
    expect(screen.getByText("Hírek")).toBeVisible()
    expect(screen.getByText("Hírek")).toHaveAttribute("data-selected", "true")
    // The next read of the same tree keeps a node closed by hand.
    await userEvent.click(
      screen.getByRole("button", { name: toggleName("Rólunk") })
    )
    show([...read], 9)
    expect(screen.getByText("Hírek")).not.toBeVisible()
  })

  it("tells the screen which nodes the depth cap lets take a child", () => {
    renderTree({ maxDepth: 2 })
    const offered = screen
      .getAllByRole("button")
      .map((button) => button.textContent)
      .filter((text) => text?.startsWith("+"))
    expect(offered).toEqual(["+Rólunk", "+Tanulóknak"])
  })

  it("offers a child under every node without a cap", () => {
    renderTree()
    const offered = screen
      .getAllByRole("button")
      .filter((button) => button.textContent?.startsWith("+"))
    expect(offered).toHaveLength(ITEMS.length)
  })

  it("offers no child under a cap to a node whose parent is not among the records, nor below it", () => {
    const records: Item[] = [
      ...ITEMS,
      // A live item whose parent is in the trash, and an item under it.
      { id: 7, parent_id: 70, position: 9, name: "Árva" },
      { id: 8, parent_id: 7, position: 0, name: "Árva eleme" },
    ]
    renderTree({ records, maxDepth: 3 })
    const offered = screen
      .getAllByRole("button")
      .map((button) => button.textContent)
      .filter((text) => text?.startsWith("+"))
    expect(offered).toEqual([
      "+Rólunk",
      "+Csengetési rend",
      "+Iskolatörténet",
      "+Tanulóknak",
    ])
  })
})
