// @vitest-environment node
/**
 * The pure tree model (`./tree-model.ts`, ADR 0018 §3.4): nesting, sibling
 * order, depths and whether they are the records' own, the way to a node and
 * the depth cap, with properties over arbitrary rows, including rows whose
 * parent is missing and cycles, which the server's rules forbid but the
 * model must survive; the parent that the rows give a record, the one that a
 * move has just given it included; and the part of an HTML id that a node's key gives,
 * which must be safe in an ARIA id list and never shared by two keys.
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  ancestorKeys,
  buildTree,
  canHaveChildren,
  compareSiblings,
  parentInTree,
  treeIdPart,
  treeKey,
  type BuiltTree,
  type TreeNode,
  type TreeRecord,
} from "./tree-model"
import { moveInTree } from "./tree-moves"

/** A test row: a tree record with a name. */
interface Row extends TreeRecord {
  readonly id: number
  readonly parent_id: number | null
  readonly name: string
}

/**
 * A row.
 *
 * @param id - its id.
 * @param parent_id - its parent's id, or `null`.
 * @param position - its place among its siblings.
 * @returns the row, named after its id.
 */
const row = (id: number, parent_id: number | null, position: number): Row => ({
  id,
  parent_id,
  position,
  name: `n${String(id)}`,
})

/**
 * The shape of a built tree as nested ids, for readable expectations.
 *
 * @param nodes - the nodes of one level.
 * @returns each node's id, with its children's shape after it when it has
 *   any.
 */
function shape(nodes: readonly TreeNode<Row>[]): unknown[] {
  return nodes.map((node) =>
    node.children.length === 0
      ? node.record.id
      : [node.record.id, shape(node.children)]
  )
}

/**
 * Lists every node of a tree in depth-first order, each parent before its
 * children.
 *
 * @param roots - the top-level nodes.
 * @returns the nodes.
 */
function allNodes(roots: readonly TreeNode<Row>[]): TreeNode<Row>[] {
  const out: TreeNode<Row>[] = []
  const stack = [...roots].reverse()
  for (let node = stack.pop(); node !== undefined; node = stack.pop()) {
    out.push(node)
    for (let i = node.children.length - 1; i >= 0; i -= 1) {
      stack.push(node.children[i])
    }
  }
  return out
}

/**
 * The keys of the cycle that a row is on, through the rows' parents.
 *
 * @param rows - the rows, one per id.
 * @param start - the row.
 * @returns the cycle's keys, sorted, or `undefined` when the walk up from
 *   `start` ends without coming back to it.
 */
function cycleOf(rows: readonly Row[], start: Row): string[] | undefined {
  const byId = new Map(rows.map((r) => [r.id, r]))
  const keys = [treeKey(start.id)]
  let up = start.parent_id === null ? undefined : byId.get(start.parent_id)
  for (let steps = 0; up !== undefined && steps < rows.length; steps += 1) {
    if (up === start) {
      return keys.sort()
    }
    keys.push(treeKey(up.id))
    up = up.parent_id === null ? undefined : byId.get(up.parent_id)
  }
  return undefined
}

/** The two-level menu of `tests/models/menu_items.rs`, shuffled. */
const MENU: readonly Row[] = [
  row(6, 2, 1),
  row(3, 1, 1),
  row(1, null, 0),
  row(5, 2, 0),
  row(2, null, 1),
  row(4, 1, 0),
]

/** Rows of up to 30 ids, with parents among them, missing, or none. */
const ROWS = fc
  .array(
    fc.record({
      id: fc.integer({ min: 1, max: 30 }),
      parent: fc.option(fc.integer({ min: 0, max: 31 }), { nil: null }),
      position: fc.integer({ min: 0, max: 5 }),
    }),
    { maxLength: 40 }
  )
  .map((rows) =>
    rows.map(({ id, parent, position }) => row(id, parent, position))
  )

/**
 * Checks what every built tree holds.
 *
 * @param rows - the rows it was built from.
 * @param tree - the tree.
 */
function expectWellFormed(rows: readonly Row[], tree: BuiltTree<Row>): void {
  const all = allNodes(tree.roots)
  const keys = all.map((node) => node.key)
  // Each distinct id exactly once.
  expect(new Set(keys).size).toBe(keys.length)
  expect(new Set(keys)).toEqual(new Set(rows.map((r) => treeKey(r.id))))
  expect(tree.nodes.size).toBe(keys.length)
  for (const node of all) {
    expect(tree.nodes.get(node.key)).toBe(node)
    // Children: one level deeper, in sibling order, under their parent.
    for (const child of node.children) {
      expect(child.depth).toBe(node.depth + 1)
      expect(tree.parents.get(child.key)).toBe(node.key)
      expect(child.rooted).toBe(node.rooted)
    }
    for (let i = 1; i < node.children.length; i += 1) {
      expect(
        compareSiblings(node.children[i - 1].record, node.children[i].record)
      ).toBeLessThan(0)
    }
    // A child sits under the parent its row names.
    const parent = tree.parents.get(node.key) ?? null
    if (parent !== null) {
      expect(parent).toBe(treeKey(node.record.parent_id ?? ""))
    }
    expect(ancestorKeys(tree, node.key)).toHaveLength(node.depth - 1)
  }
  for (const root of tree.roots) {
    expect(root.depth).toBe(1)
    expect(tree.parents.get(root.key)).toBeNull()
    expect(root.rooted).toBe(root.record.parent_id === null)
  }
  // The other way round: a row whose parent is in the tree sits under it,
  // but for the one row of each cycle that the cycle is cut at.
  const cut = new Set<string>()
  for (const r of rows) {
    if (r.parent_id === null || !tree.nodes.has(treeKey(r.parent_id))) {
      expect(tree.parents.get(treeKey(r.id))).toBeNull()
    } else if (tree.parents.get(treeKey(r.id)) === null) {
      const cycle = cycleOf(rows, r)
      expect(cycle).toBeDefined()
      const name = String(cycle)
      expect(cut.has(name)).toBe(false)
      cut.add(name)
    } else {
      expect(tree.parents.get(treeKey(r.id))).toBe(treeKey(r.parent_id))
    }
  }
}

describe("buildTree", () => {
  it("nests the menu by parent, each level in position order", () => {
    const tree = buildTree(MENU)
    expect(shape(tree.roots)).toEqual([
      [1, [4, 3]],
      [2, [5, 6]],
    ])
    expect(tree.nodes.get("5")?.depth).toBe(2)
    expect(tree.nodes.get("1")?.depth).toBe(1)
    expect(allNodes(tree.roots).map((node) => node.record.id)).toEqual([
      1, 4, 3, 2, 5, 6,
    ])
    expect(allNodes(tree.roots).every((node) => node.rooted)).toBe(true)
    expectWellFormed(MENU, tree)
  })

  it("orders siblings that share a position by id, numbers by value", () => {
    const tree = buildTree([row(10, null, 0), row(9, null, 0), row(2, null, 1)])
    expect(shape(tree.roots)).toEqual([9, 10, 2])
    const named = buildTree<TreeRecord>([
      { id: "b", parent_id: null, position: 0 },
      { id: "a", parent_id: null, position: 0 },
    ])
    expect(named.roots.map((node) => node.key)).toEqual(["a", "b"])
  })

  it("puts a row whose parent is not among the rows on the top level, not rooted, nor anything below it", () => {
    const rows = [row(1, null, 0), row(8, 7, 0), row(3, 1, 0), row(9, 8, 0)]
    const tree = buildTree(rows)
    expect(shape(tree.roots)).toEqual([
      [1, [3]],
      [8, [9]],
    ])
    expect(tree.parents.get("8")).toBeNull()
    expect(tree.nodes.get("1")?.rooted).toBe(true)
    expect(tree.nodes.get("3")?.rooted).toBe(true)
    expect(tree.nodes.get("8")?.rooted).toBe(false)
    expect(tree.nodes.get("9")?.rooted).toBe(false)
    expectWellFormed(rows, tree)
  })

  it("shows the rows of a cycle once each, cut at the first of them", () => {
    const rows = [row(1, 2, 0), row(2, 1, 1), row(3, 2, 0), row(4, null, 0)]
    const tree = buildTree(rows)
    expect(shape(tree.roots)).toEqual([4, [1, [[2, [3]]]]])
    expect(tree.nodes.get("4")?.rooted).toBe(true)
    expect(tree.nodes.get("3")?.rooted).toBe(false)
    expectWellFormed(rows, tree)
    // A row that is its own parent.
    expect(shape(buildTree([row(5, 5, 0)]).roots)).toEqual([5])
  })

  it("keeps a row that hangs below a cycle under its parent, even when it comes first in sibling order", () => {
    // 3 sorts before both rows of the cycle, but its parent is 2: the cycle
    // is cut at 1, its first row, and 3 stays under 2.
    const rows = [row(1, 2, 1), row(2, 1, 1), row(3, 2, 0)]
    const tree = buildTree(rows)
    expect(shape(tree.roots)).toEqual([[1, [[2, [3]]]]])
    expect(tree.parents.get("3")).toBe("2")
    expectWellFormed(rows, tree)
    // Two cycles, one with a chain below it: each is cut once.
    const two = [
      row(10, 11, 0),
      row(11, 12, 0),
      row(12, 10, 0),
      row(13, 12, 0),
      row(20, 21, 2),
      row(21, 20, 1),
    ]
    const both = buildTree(two)
    expect(shape(both.roots)).toEqual([
      [10, [[12, [11, 13]]]],
      [21, [20]],
    ])
    expectWellFormed(two, both)
  })

  it("keeps the first of two rows with one id, a number and its text alike", () => {
    const tree = buildTree<TreeRecord>([
      { id: 1, parent_id: null, position: 0 },
      { id: "1", parent_id: null, position: 1 },
    ])
    expect(tree.roots).toHaveLength(1)
    expect(tree.roots[0].record.id).toBe(1)
  })

  it("builds a long chain without recursion", () => {
    const rows = Array.from({ length: 20_000 }, (_, i) =>
      row(i + 1, i === 0 ? null : i, 0)
    )
    const tree = buildTree(rows)
    expect(tree.nodes.get("20000")?.depth).toBe(20_000)
    expect(ancestorKeys(tree, 20_000)).toHaveLength(19_999)
  })

  it("is empty for no rows", () => {
    const tree = buildTree<Row>([])
    expect(tree.roots).toEqual([])
    expect(tree.nodes.size).toBe(0)
  })

  it("holds every row once, nested by its parent, whatever the rows", () => {
    fc.assert(
      fc.property(ROWS, (rows) => {
        // The first row of an id is the one that counts.
        const first = [
          ...new Map(rows.toReversed().map((r) => [r.id, r])).values(),
        ]
        const tree = buildTree(rows)
        expectWellFormed(first, tree)
        // A row whose parent is live and reachable sits under it.
        for (const r of first) {
          const parent = tree.parents.get(treeKey(r.id))
          if (r.parent_id === null || !tree.nodes.has(treeKey(r.parent_id))) {
            expect(parent).toBeNull()
          }
        }
      })
    )
  })

  it("does not depend on the order of the rows", () => {
    fc.assert(
      fc.property(
        ROWS.map((rows) => [
          ...new Map(rows.map((r) => [r.id, r])).values(),
        ]).chain((rows) =>
          fc.tuple(
            fc.constant(rows),
            fc.shuffledSubarray(rows, {
              minLength: rows.length,
              maxLength: rows.length,
            })
          )
        ),
        ([rows, shuffled]) => {
          const ids = (tree: BuiltTree<Row>) =>
            allNodes(tree.roots).map((node) => [
              node.key,
              node.depth,
              node.rooted,
            ])
          expect(ids(buildTree(shuffled))).toEqual(ids(buildTree(rows)))
        }
      )
    )
  })
})

describe("ancestorKeys", () => {
  it("names the way from the top level down to the parent", () => {
    const tree = buildTree([row(1, null, 0), row(2, 1, 0), row(3, 2, 0)])
    expect(ancestorKeys(tree, 3)).toEqual(["1", "2"])
    expect(ancestorKeys(tree, "3")).toEqual(["1", "2"])
    expect(ancestorKeys(tree, 1)).toEqual([])
    expect(ancestorKeys(tree, 99)).toEqual([])
  })
})

describe("canHaveChildren", () => {
  /**
   * A node's depth and whether it is the record's own.
   *
   * @param depth - the depth in the built tree.
   * @param rooted - whether it is the record's own.
   * @returns what `canHaveChildren` reads.
   */
  const at = (depth: number, rooted = true) => ({ depth, rooted })

  it("lets a node take a child only above the cap (ADR 0018 §3.2)", () => {
    expect(canHaveChildren(at(1), 2)).toBe(true)
    expect(canHaveChildren(at(2), 2)).toBe(false)
    expect(canHaveChildren(at(3), 2)).toBe(false)
    expect(canHaveChildren(at(1), 1)).toBe(false)
    expect(canHaveChildren(at(50), undefined)).toBe(true)
  })

  it("lets a node whose depth is not its record's own take none under a cap, and any without one", () => {
    expect(canHaveChildren(at(1, false), 2)).toBe(false)
    expect(canHaveChildren(at(1, false), 5)).toBe(false)
    expect(canHaveChildren(at(1, false), undefined)).toBe(true)
    // The menu's case: a live item whose menücsoport is in the trash.
    const tree = buildTree([row(1, null, 0), row(2, 7, 0)])
    expect(canHaveChildren(tree.nodes.get("1") ?? at(0), 2)).toBe(true)
    expect(canHaveChildren(tree.nodes.get("2") ?? at(0), 2)).toBe(false)
  })

  it("agrees with the depth a child would have", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 1, max: 100 }),
        fc.integer({ min: 1, max: 100 }),
        fc.boolean(),
        (depth, cap, rooted) => {
          expect(canHaveChildren(at(depth, rooted), cap)).toBe(
            rooted && depth + 1 <= cap
          )
          expect(canHaveChildren(at(depth, rooted), undefined)).toBe(true)
        }
      )
    )
  })
})

describe("compareSiblings", () => {
  it("is a total order on position, then id", () => {
    fc.assert(
      fc.property(
        fc.array(
          fc.record({
            id: fc.oneof(fc.integer({ min: 1, max: 50 }), fc.string()),
            position: fc.integer({ min: 0, max: 3 }),
          }),
          { maxLength: 20 }
        ),
        (records) => {
          const rows = records.map((r) => ({ ...r, parent_id: null }))
          const sorted = [...rows].sort(compareSiblings)
          // Every earlier row comes first, not only the neighbour: the order
          // is transitive, also across numeric and text ids.
          sorted.forEach((a, i) => {
            for (const b of sorted.slice(i + 1)) {
              expect(a.position).toBeLessThanOrEqual(b.position)
              expect(compareSiblings(a, b)).toBeLessThanOrEqual(0)
              expect(compareSiblings(b, a)).toBeGreaterThanOrEqual(0)
            }
          })
        }
      )
    )
  })
})

describe("parentInTree", () => {
  it("gives the parent's row, null on the top level, and undefined when the rows do not tell", () => {
    const rows = [row(1, null, 0), row(2, 1, 0), row(3, 9, 0)]
    expect(parentInTree(rows, 2)).toBe(rows[0])
    expect(parentInTree(rows, "2")).toBe(rows[0])
    expect(parentInTree(rows, 1)).toBeNull()
    // Its parent is not among the rows, nor is the record itself.
    expect(parentInTree(rows, 3)).toBeUndefined()
    expect(parentInTree(rows, 4)).toBeUndefined()
    expect(parentInTree([], 1)).toBeUndefined()
  })

  it("gives the parent that a move has just given the record", () => {
    const rows = [row(1, null, 0), row(2, 1, 0), row(3, null, 1)]
    const under = moveInTree(rows, 2, 3, 0, undefined)
    expect(under && parentInTree(under, 2)).toMatchObject({ id: 3 })
    const top = moveInTree(rows, 2, null, 0, undefined)
    expect(top && parentInTree(top, 2)).toBeNull()
  })

  it("gives the row above the record's node in a tree without gaps and cycles", () => {
    // Each row's parent is an earlier one, or none.
    const rowsOf = fc
      .array(fc.option(fc.nat()), { minLength: 1, maxLength: 12 })
      .map((parents) =>
        parents.map((parent, id) =>
          row(id, parent === null || id === 0 ? null : parent % id, id)
        )
      )
    fc.assert(
      fc.property(rowsOf, (rows) => {
        const { parents } = buildTree(rows)
        for (const { id } of rows) {
          const parent = parentInTree(rows, id)
          expect(parent == null ? parent : treeKey(parent.id)).toBe(
            parents.get(treeKey(id))
          )
        }
      })
    )
  })
})

/**
 * Reads an id part back into its key, the inverse that {@link treeIdPart}
 * promises: each `_` and its four hexadecimal digits is one UTF-16 code
 * unit, everything else stands for itself.
 *
 * @param part - an id part.
 * @returns the key it was made from.
 */
function fromIdPart(part: string): string {
  return part.replace(/_([0-9a-f]{4})/g, (_, hex: string) =>
    String.fromCharCode(Number.parseInt(hex, 16))
  )
}

/** Keys made of the characters that an id part writes out or keeps. */
const AWKWARD_KEYS = fc.string({
  unit: fc.constantFrom(
    "a",
    "Z",
    "0",
    "-",
    "_",
    " ",
    "\t",
    "\n",
    '"',
    "#",
    ".",
    "é",
    "ű",
    "\ud83d",
    "\ude00"
  ),
  maxLength: 12,
})

describe("treeIdPart", () => {
  it("keeps letters, digits and hyphens, and writes out every other code unit", () => {
    expect(treeIdPart("7")).toBe("7")
    expect(treeIdPart(treeKey(1234))).toBe("1234")
    expect(treeIdPart("menu-7")).toBe("menu-7")
    expect(treeIdPart("a b")).toBe("a_0020b")
    expect(treeIdPart("_")).toBe("_005f")
    expect(treeIdPart("menü")).toBe("men_00fc")
    expect(treeIdPart("1.5")).toBe("1_002e5")
    // A surrogate pair as two units, and a lone half as one.
    expect(treeIdPart("😀")).toBe("_d83d_de00")
    expect(treeIdPart("\ud800")).toBe("_d800")
    expect(treeIdPart("")).toBe("")
  })

  it("gives a numeric id its digits", () => {
    fc.assert(
      fc.property(fc.nat(), (id) => {
        expect(treeIdPart(treeKey(id))).toBe(String(id))
      })
    )
  })

  it("holds only id-safe characters and reads back to its key, so two keys never share a part", () => {
    fc.assert(
      fc.property(
        fc.oneof(AWKWARD_KEYS, fc.string({ unit: "binary" })),
        (key) => {
          const part = treeIdPart(key)
          expect(part).toMatch(/^[A-Za-z0-9_-]*$/)
          expect(fromIdPart(part)).toBe(key)
        }
      )
    )
    fc.assert(
      fc.property(AWKWARD_KEYS, AWKWARD_KEYS, (a, b) => {
        expect(treeIdPart(a) === treeIdPart(b)).toBe(a === b)
      })
    )
  })
})
