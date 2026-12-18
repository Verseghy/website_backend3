// @vitest-environment node
/**
 * The pure moves of the tree (`./tree-moves.ts`, ADR 0018 §3.2, §3.3, §3.4):
 * the shared move cases, `tests/fixtures/menu_move_cases.json`, which the
 * Rust test `tests/domain/menu_move_cases.rs` runs against the server's
 * plans of a move ("one shared JSON file of move cases runs in both test
 * suites so the two cannot drift"), both tables of it; the clamping; the
 * places that the „Fel” and „Le” buttons read; a move of the flat records
 * among siblings and in the tree; the depth, the height, the records
 * below a record and the check of a new parent; and the targets of „Fel”,
 * „Le”, „Beljebb” and „Kijjebb”, with properties over arbitrary lists and
 * forests: no move yields a cycle or a depth over the cap, every refusal is
 * the one that the rules give, and every button's target is a move that
 * the server takes.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { compareSiblings, treeKey, type TreeRecord } from "./tree-model"
import {
  checkNewParent,
  depthOf,
  descendantKeys,
  heightOf,
  insertionIndex,
  moveInTree,
  moveWithin,
  nodeMoves,
  planMove,
  planTreeMove,
  siblingPlaces,
  siblingsOf,
  type TreeMoveRefusal,
} from "./tree-moves"

/** One case of the shared table, as the file holds it. */
interface MoveCase {
  readonly name: string
  readonly siblings: readonly {
    readonly id: number
    readonly position: number
  }[]
  readonly move: { readonly id: number; readonly index: number }
  readonly order: readonly number[] | null
  readonly changed: readonly number[] | null
}

/** The members every case has, and no other. */
const CASE_MEMBERS = ["changed", "move", "name", "order", "siblings"]

/**
 * Tells whether a value is a list of whole numbers.
 *
 * @param value - a member of a case.
 * @returns whether it is an array of safe integers.
 */
function isIntegers(value: unknown): value is number[] {
  return (
    Array.isArray(value) &&
    value.every((each) => Number.isSafeInteger(each as number))
  )
}

/**
 * Reads one case of the file, failing the test with the case's position
 * when it is not what the file's description says.
 *
 * @param value - the parsed case.
 * @param index - its position in the file, for the message.
 * @returns the case.
 */
function readCase(value: unknown, index: number): MoveCase {
  const where = `case ${index} of tests/fixtures/menu_move_cases.json`
  expect(typeof value === "object" && value !== null, where).toBe(true)
  const member = value as Record<string, unknown>
  expect(Object.keys(member).sort(), where).toEqual(CASE_MEMBERS)
  const { name, siblings, move, order, changed } = member
  expect(typeof name === "string" && name.trim() !== "", where).toBe(true)
  const label = `${where} (${String(name)})`
  expect(Array.isArray(siblings), `${label}: siblings`).toBe(true)
  for (const sibling of siblings as unknown[]) {
    expect(Object.keys(sibling as object).sort(), label).toEqual([
      "id",
      "position",
    ])
    const { id, position } = sibling as Record<string, unknown>
    expect(
      Number.isSafeInteger(id) && Number.isSafeInteger(position),
      label
    ).toBe(true)
  }
  expect(Object.keys(move as object).sort(), `${label}: move`).toEqual([
    "id",
    "index",
  ])
  const { id, index: moveIndex } = move as Record<string, unknown>
  expect(
    Number.isSafeInteger(id) && Number.isSafeInteger(moveIndex),
    label
  ).toBe(true)
  expect(
    (order === null && changed === null) ||
      (isIntegers(order) && isIntegers(changed)),
    `${label}: order and changed are both null or both lists`
  ).toBe(true)
  return {
    name: name as string,
    siblings: siblings as MoveCase["siblings"],
    move: move as MoveCase["move"],
    order: order as MoveCase["order"],
    changed: changed as MoveCase["changed"],
  }
}

/** Every case of the file, read and checked. */
function readCases(): MoveCase[] {
  const text = readFileSync(
    resolve(
      import.meta.dirname,
      "../../../../tests/fixtures/menu_move_cases.json"
    ),
    "utf8"
  )
  const file = JSON.parse(text) as Record<string, unknown>
  expect(Object.keys(file).sort()).toEqual([
    "cases",
    "description",
    "parent_cases",
  ])
  expect(typeof file.description).toBe("string")
  expect(Array.isArray(file.cases)).toBe(true)
  return (file.cases as unknown[]).map(readCase)
}

/** One move in a tree of the shared table, as the file holds it. */
interface TreeCase {
  readonly name: string
  readonly nodes: readonly {
    readonly id: number
    readonly parent_id: number | null
    readonly position: number
  }[]
  readonly move: {
    readonly id: number
    readonly parentId: number | null
    readonly index: number
  }
  readonly max_depth: number | null
  readonly refusal: TreeMoveRefusal | null
  readonly order: readonly number[] | null
  readonly left: readonly number[] | null
  readonly changed: readonly number[] | null
}

/** The members every tree case has, and no other. */
const TREE_CASE_MEMBERS = [
  "changed",
  "left",
  "max_depth",
  "move",
  "name",
  "nodes",
  "order",
  "refusal",
]

/** The refusals that a tree case may name. */
const REFUSALS = ["not_found", "unknown_parent", "cycle", "max_depth"]

/**
 * Tells whether a value is a whole number or `null`.
 *
 * @param value - a member of a case.
 * @returns whether it is a safe integer or `null`.
 */
function isIntegerOrNull(value: unknown): boolean {
  return value === null || Number.isSafeInteger(value)
}

/**
 * Reads one tree case of the file, failing the test with the case's
 * position when it is not what the file's description says.
 *
 * @param value - the parsed case.
 * @param index - its position in `parent_cases`, for the message.
 * @returns the case.
 */
function readTreeCase(value: unknown, index: number): TreeCase {
  const where = `parent case ${index} of tests/fixtures/menu_move_cases.json`
  expect(typeof value === "object" && value !== null, where).toBe(true)
  const member = value as Record<string, unknown>
  expect(Object.keys(member).sort(), where).toEqual(TREE_CASE_MEMBERS)
  const { name, nodes, move, refusal, order, left, changed } = member
  expect(typeof name === "string" && name.trim() !== "", where).toBe(true)
  const label = `${where} (${String(name)})`
  expect(Array.isArray(nodes), `${label}: nodes`).toBe(true)
  for (const node of nodes as unknown[]) {
    expect(Object.keys(node as object).sort(), label).toEqual([
      "id",
      "parent_id",
      "position",
    ])
    const { id, parent_id, position } = node as Record<string, unknown>
    expect(
      Number.isSafeInteger(id) &&
        isIntegerOrNull(parent_id) &&
        Number.isSafeInteger(position),
      label
    ).toBe(true)
  }
  expect(Object.keys(move as object).sort(), `${label}: move`).toEqual([
    "id",
    "index",
    "parentId",
  ])
  const { id, parentId, index: moveIndex } = move as Record<string, unknown>
  expect(
    Number.isSafeInteger(id) &&
      isIntegerOrNull(parentId) &&
      Number.isSafeInteger(moveIndex),
    label
  ).toBe(true)
  expect(isIntegerOrNull(member.max_depth), `${label}: max_depth`).toBe(true)
  expect(
    refusal === null || REFUSALS.includes(refusal as string),
    `${label}: refusal`
  ).toBe(true)
  expect(
    refusal === null
      ? isIntegers(order) && isIntegers(left) && isIntegers(changed)
      : order === null && left === null && changed === null,
    `${label}: order, left and changed are lists, or null for a refusal`
  ).toBe(true)
  return value as TreeCase
}

/** Every tree case of the file, read and checked. */
function readTreeCases(): TreeCase[] {
  const text = readFileSync(
    resolve(
      import.meta.dirname,
      "../../../../tests/fixtures/menu_move_cases.json"
    ),
    "utf8"
  )
  const file = JSON.parse(text) as Record<string, unknown>
  expect(Array.isArray(file.parent_cases)).toBe(true)
  return (file.parent_cases as unknown[]).map(readTreeCase)
}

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
 * @param position - its stored position.
 * @returns the row, named after its id.
 */
const row = (id: number, parent_id: number | null, position: number): Row => ({
  id,
  parent_id,
  position,
  name: `Menüpont ${String(id)}`,
})

/** Rólunk (1) with three items, and two other top-level items. */
const MENU: readonly Row[] = [
  row(1, null, 0),
  row(2, null, 1),
  row(3, null, 2),
  row(10, 1, 0),
  row(11, 1, 1),
  row(12, 1, 2),
]

/** Lists of one parent's records: unique ids and unique positions. */
const siblingLists = fc
  .uniqueArray(fc.integer({ min: 1, max: 1_000 }), {
    minLength: 1,
    maxLength: 12,
  })
  .chain((ids) =>
    fc
      .uniqueArray(fc.integer({ min: 0, max: 40 }), {
        minLength: ids.length,
        maxLength: ids.length,
      })
      .map((positions) =>
        ids.map((id, at) => ({ id, position: positions[at] }))
      )
  )

/** A list and a move of one of its records to any index. */
const moves = siblingLists.chain((siblings) =>
  fc.record({
    siblings: fc.constant(siblings),
    id: fc.constantFrom(...siblings.map((sibling) => sibling.id)),
    index: fc.integer({ min: -5, max: 20 }),
  })
)

describe("the shared move cases", () => {
  const cases = readCases()

  it("are many, with unique names", () => {
    expect(cases.length).toBeGreaterThan(0)
    expect(new Set(cases.map((each) => each.name)).size).toBe(cases.length)
  })

  it.each(cases.map((each) => [each.name, each] as const))(
    "%s",
    (_name, { siblings, move, order, changed }) => {
      const plan = planMove(siblings, move.id, move.index)
      if (order === null) {
        expect(plan).toBeUndefined()
        return
      }
      expect(plan).toEqual({ order, changed })
      // The flat records move the same way, under any parent, when the
      // move keeps the parent: no cap and no parent row come into it.
      const records = siblings.map(({ id, position }) => row(id, 7, position))
      const moved = moveInTree(records, move.id, 7, move.index, undefined)
      expect(
        moved
          ?.slice()
          .sort(compareSiblings)
          .map(({ id, position }) => [id, position])
      ).toEqual(order.map((id, position) => [id, position]))
    }
  )
})

describe("insertionIndex", () => {
  it.each([
    [-1, 3, 0],
    [0, 3, 0],
    [2, 3, 2],
    [3, 3, 3],
    [4, 3, 3],
    [Number.MAX_SAFE_INTEGER, 3, 3],
    [Number.MIN_SAFE_INTEGER, 3, 0],
    [1.5, 3, 1],
    [Number.NaN, 3, 0],
    [5, 0, 0],
  ])("puts index %d among %d others at %d", (index, others, expected) => {
    expect(insertionIndex(index, others)).toBe(expected)
  })

  it("always lands within the list", () => {
    fc.assert(
      fc.property(fc.double(), fc.nat({ max: 1_000 }), (index, others) => {
        const at = insertionIndex(index, others)
        expect(Number.isInteger(at)).toBe(true)
        expect(at).toBeGreaterThanOrEqual(0)
        expect(at).toBeLessThanOrEqual(others)
      })
    )
  })
})

describe("moveWithin", () => {
  it("moves an id and keeps the others in their order", () => {
    expect(moveWithin([1, 2, 3, 4], 2, 3)).toEqual([1, 3, 4, 2])
    expect(moveWithin([1, 2, 3, 4], 4, 0)).toEqual([4, 1, 2, 3])
    expect(moveWithin([1, 2, 3, 4], 3, 2)).toEqual([1, 2, 3, 4])
  })

  it("finds an id by its text", () => {
    expect(moveWithin([1, 2, 3], "3", 0)).toEqual([3, 1, 2])
  })

  it("answers nothing for an id that is not in the list", () => {
    expect(moveWithin([1, 2, 3], 4, 0)).toBeUndefined()
    expect(moveWithin([], 1, 0)).toBeUndefined()
  })

  it("puts the id at its clamped index and the others in their order", () => {
    fc.assert(
      fc.property(moves, ({ siblings, id, index }) => {
        const order = siblings.map((sibling) => sibling.id)
        const moved = moveWithin(order, id, index)
        expect(moved).toBeDefined()
        expect(moved).toHaveLength(order.length)
        expect(moved?.indexOf(id)).toBe(insertionIndex(index, order.length - 1))
        expect(moved?.filter((each) => each !== id)).toEqual(
          order.filter((each) => each !== id)
        )
      })
    )
  })
})

describe("planMove", () => {
  it("leaves no gap and no repeated position, and changes only what moved", () => {
    fc.assert(
      fc.property(moves, ({ siblings, id, index }) => {
        const plan = planMove(siblings, id, index)
        expect(plan).toBeDefined()
        const order = plan?.order ?? []
        expect([...order].sort((a, b) => Number(a) - Number(b))).toEqual(
          siblings.map((sibling) => sibling.id).sort((a, b) => a - b)
        )
        const stored = new Map(
          siblings.map((sibling) => [sibling.id, sibling.position])
        )
        expect(plan?.changed).toEqual(
          order.filter(
            (each, position) => stored.get(Number(each)) !== position
          )
        )
      })
    )
  })
})

describe("siblingsOf and siblingPlaces", () => {
  it("read the list of a record's parent, the top level being one list", () => {
    expect(siblingsOf(MENU, row(11, 1, 1)).map(({ id }) => id)).toEqual([
      10, 11, 12,
    ])
    expect(siblingsOf(MENU, row(2, null, 1)).map(({ id }) => id)).toEqual([
      1, 2, 3,
    ])
    // A parent's id as text names the same list.
    expect(
      siblingsOf(MENU, { id: "11", parent_id: "1", position: 1 }).map(
        ({ id }) => id
      )
    ).toEqual([10, 11, 12])
  })

  it("give each record its index in its list and the list's length", () => {
    const places = siblingPlaces([...MENU].reverse())
    expect(places.get("1")).toEqual({ index: 0, count: 3 })
    expect(places.get("3")).toEqual({ index: 2, count: 3 })
    expect(places.get("10")).toEqual({ index: 0, count: 3 })
    expect(places.get("12")).toEqual({ index: 2, count: 3 })
    expect(siblingPlaces([row(5, 4, 9)]).get("5")).toEqual({
      index: 0,
      count: 1,
    })
  })

  it("order a list by position, then by id, as the server does", () => {
    const places = siblingPlaces([row(8, null, 1), row(7, null, 1)])
    expect([places.get("7"), places.get("8")]).toEqual([
      { index: 0, count: 2 },
      { index: 1, count: 2 },
    ])
  })
})

describe("moveInTree, when the parent stays", () => {
  it("renumbers the record's list and leaves every other record as it was", () => {
    const moved = moveInTree(MENU, 12, 1, 0, 2)
    expect(moved).toBeDefined()
    expect(moved?.map(({ id, position }) => [id, position])).toEqual([
      [1, 0],
      [2, 1],
      [3, 2],
      [10, 1],
      [11, 2],
      [12, 0],
    ])
    // The records that keep their place are the same objects.
    expect(moved?.slice(0, 3)).toEqual(MENU.slice(0, 3))
    expect(moved?.[0]).toBe(MENU[0])
    expect(moved?.[3]).not.toBe(MENU[3])
    expect(moved?.[3]).toEqual({ ...MENU[3], position: 1 })
  })

  it("answers nothing for an id that no record has", () => {
    expect(moveInTree(MENU, 99, 1, 0, 2)).toBeUndefined()
  })

  it("returns the records unchanged for a move to the record's own place", () => {
    const moved = moveInTree(MENU, 2, null, 1, 2)
    expect(moved).toEqual(MENU)
    moved?.forEach((each, at) => {
      expect(each).toBe(MENU[at])
    })
  })

  it("gives the list the places of the plan and touches no other list", () => {
    fc.assert(
      fc.property(moves, ({ siblings, id, index }) => {
        const records = [
          ...siblings.map((sibling) =>
            row(sibling.id, 5_000, sibling.position)
          ),
          row(5_000, null, 0),
          row(5_001, 5_002, 99),
          row(5_002, 9_999, 3),
        ].filter(
          // An id of the list must not stand for another record too.
          (each, at, all) =>
            all.findIndex((other) => other.id === each.id) === at
        )
        const moved = moveInTree(records, id, 5_000, index, undefined)
        const plan = planMove(siblings, id, index)
        expect(moved).toBeDefined()
        // The list is on the second level and the parent stays, so even a
        // cap of one level refuses nothing: the move changes no level.
        expect(moveInTree(records, id, 5_000, index, 1)).toEqual(moved)
        expect(
          siblingsOf(moved ?? [], row(id, 5_000, 0)).map((each) =>
            treeKey(each.id)
          )
        ).toEqual(plan?.order.map(treeKey))
        siblingsOf(moved ?? [], row(id, 5_000, 0)).forEach((each, position) => {
          expect(each.position).toBe(position)
        })
        for (const other of (moved ?? []).filter(
          (each) => each.parent_id !== 5_000
        )) {
          expect(other).toBe(records.find((each) => each.id === other.id))
        }
      })
    )
  })
})

describe("the shared tree cases", () => {
  const cases = readTreeCases()

  it("are many, with names that no sibling case has", () => {
    expect(cases.length).toBeGreaterThan(0)
    const names = [...readCases(), ...cases].map((each) => each.name)
    expect(new Set(names).size).toBe(names.length)
  })

  it.each(cases.map((each) => [each.name, each] as const))(
    "%s",
    (_name, { nodes, move, max_depth, refusal, order, left, changed }) => {
      const records = nodes.map(({ id, parent_id, position }) =>
        row(id, parent_id, position)
      )
      const cap = max_depth ?? undefined
      const outcome = planTreeMove(
        records,
        move.id,
        move.parentId,
        move.index,
        cap
      )
      const moved = moveInTree(records, move.id, move.parentId, move.index, cap)
      if (refusal !== null) {
        expect(outcome).toEqual({ refusal })
        expect(moved).toBeUndefined()
        return
      }
      const stored = records.find((each) => each.id === move.id)
      expect(outcome).toEqual({
        plan: {
          parentId: move.parentId,
          reparented: stored?.parent_id !== move.parentId,
          order,
          left,
          changed,
        },
      })
      // The flat records move the same way: both lists get their new
      // positions, and the record its new parent.
      const list = (parent: number | null) =>
        (moved ?? [])
          .filter((each) => each.parent_id === parent)
          .sort(compareSiblings)
          .map(({ id, position }) => [id, position])
      expect(list(move.parentId)).toEqual(
        (order ?? []).map((id, position) => [id, position])
      )
      if (stored !== undefined && stored.parent_id !== move.parentId) {
        expect(list(stored.parent_id)).toEqual(
          (left ?? []).map((id, position) => [id, position])
        )
      }
    }
  )
})

/** A menu of three levels: 1 (with 10, which has 100, and 11), 2 and 3. */
const DEEP: readonly Row[] = [
  row(100, 10, 0),
  row(1, null, 0),
  row(11, 1, 1),
  row(10, 1, 0),
  row(2, null, 1),
  row(3, null, 2),
]

describe("depthOf, heightOf and descendantKeys", () => {
  it("count the levels up to the top and down to the deepest record", () => {
    expect(
      [1, 10, 100, 2].map((id) => [depthOf(DEEP, id), heightOf(DEEP, id)])
    ).toEqual([
      [1, 3],
      [2, 2],
      [3, 1],
      [1, 1],
    ])
    expect([...descendantKeys(DEEP, 1)].sort()).toEqual(["10", "100", "11"])
    expect([...descendantKeys(DEEP, 100)]).toEqual([])
    // An id as text names the same record.
    expect(depthOf(DEEP, "100")).toBe(3)
  })

  it("answer nothing for a missing record or one off the top level", () => {
    expect(depthOf(DEEP, 99)).toBeUndefined()
    expect(heightOf(DEEP, 99)).toBeUndefined()
    expect([...descendantKeys(DEEP, 99)]).toEqual([])
    // A parent that is not among the rows, and a cycle of stored rows.
    const broken = [row(1, 77, 0), row(2, 1, 0), row(3, 4, 0), row(4, 3, 0)]
    expect(depthOf(broken, 2)).toBeUndefined()
    expect(depthOf(broken, 3)).toBeUndefined()
    expect(depthOf([row(5, 5, 0)], 5)).toBeUndefined()
    // Rows on a cycle are counted once.
    expect([...descendantKeys(broken, 3)]).toEqual(["4"])
    expect(heightOf(broken, 3)).toBe(2)
  })
})

describe("checkNewParent", () => {
  it("checks the rules in the server's order", () => {
    expect(checkNewParent(DEEP, 99, null, 2)).toBe("not_found")
    expect(checkNewParent(DEEP, 2, 99, 2)).toBe("unknown_parent")
    expect(checkNewParent(DEEP, 1, 1, 2)).toBe("cycle")
    expect(checkNewParent(DEEP, 1, 100, undefined)).toBe("cycle")
    expect(checkNewParent(DEEP, 2, 10, 2)).toBe("max_depth")
    expect(checkNewParent(DEEP, 2, 10, 3)).toBeUndefined()
    expect(checkNewParent(DEEP, 2, 1, 2)).toBeUndefined()
    // A subtree deeper than the cap fits nowhere, not even on top.
    expect(checkNewParent(DEEP, 1, null, 2)).toBe("max_depth")
    expect(checkNewParent(DEEP, 1, null, 3)).toBeUndefined()
    expect(checkNewParent(DEEP, 1, 2, undefined)).toBeUndefined()
    // A parent whose depth cannot be counted is refused under a cap only.
    const broken = [row(1, 77, 0), row(2, null, 0)]
    expect(checkNewParent(broken, 2, 1, 5)).toBe("broken_ancestry")
    expect(checkNewParent(broken, 2, 1, undefined)).toBeUndefined()
  })

  it("takes a new record, of one level, under any parent with room", () => {
    expect(checkNewParent(DEEP, undefined, null, 2)).toBeUndefined()
    expect(checkNewParent(DEEP, undefined, 1, 2)).toBeUndefined()
    expect(checkNewParent(DEEP, undefined, 10, 2)).toBe("max_depth")
    expect(checkNewParent(DEEP, undefined, 99, 2)).toBe("unknown_parent")
    expect(checkNewParent([], undefined, null, 1)).toBeUndefined()
  })
})

describe("nodeMoves", () => {
  it("offers „Beljebb” under the sibling above and „Kijjebb” after the parent", () => {
    // The second item of Rólunk: under 10 would be a third level.
    expect(nodeMoves(MENU, row(11, 1, 1), 2)).toEqual({
      up: { parentId: 1, index: 0 },
      down: { parentId: 1, index: 2 },
      out: { parentId: null, index: 1 },
    })
    expect(nodeMoves(MENU, row(11, 1, 1), undefined)).toEqual({
      up: { parentId: 1, index: 0 },
      down: { parentId: 1, index: 2 },
      in: { parentId: 10, index: 0 },
      out: { parentId: null, index: 1 },
    })
    // A top-level item without children goes last under the one above it.
    expect(nodeMoves(MENU, row(2, null, 1), 2)).toEqual({
      up: { parentId: null, index: 0 },
      down: { parentId: null, index: 2 },
      in: { parentId: 1, index: 3 },
    })
    // The first item has nothing above it.
    expect(nodeMoves(MENU, row(1, null, 0), 2)).toEqual({
      down: { parentId: null, index: 1 },
    })
    // A record with children takes them a level down: not under a cap of
    // two.
    const grouped = [...MENU, row(20, 2, 0)]
    expect(nodeMoves(grouped, row(2, null, 1), 2).in).toBeUndefined()
    expect(nodeMoves(grouped, row(2, null, 1), 3).in).toEqual({
      parentId: 1,
      index: 3,
    })
  })

  it("offers nothing for a record that is not in the tree, and no „Kijjebb” without its parent", () => {
    expect(nodeMoves(MENU, row(99, null, 0), 2)).toEqual({})
    expect(nodeMoves([row(5, 4, 0), row(6, 4, 1)], row(6, 4, 1), 2)).toEqual({
      up: { parentId: 4, index: 0 },
    })
  })
})

describe("moveInTree", () => {
  it("takes a record to another parent and renumbers both lists", () => {
    const moved = moveInTree(MENU, 11, null, 1, 2)
    expect(
      moved?.map(({ id, parent_id, position }) => [id, parent_id, position])
    ).toEqual([
      [1, null, 0],
      [2, null, 2],
      [3, null, 3],
      [10, 1, 0],
      [11, null, 1],
      [12, 1, 1],
    ])
    // The records that keep their place are the same objects.
    expect(moved?.[0]).toBe(MENU[0])
    expect(moved?.[3]).toBe(MENU[3])
  })

  it("answers nothing for a move that the server refuses", () => {
    expect(moveInTree(MENU, 1, 10, 0, 2)).toBeUndefined()
    expect(moveInTree(MENU, 2, 10, 0, 2)).toBeUndefined()
    expect(moveInTree(MENU, 99, null, 0, 2)).toBeUndefined()
  })
})

/**
 * A forest within a cap, and the cap: each record under nothing or under a
 * record made before it that has room below it, with positions that are
 * unique and not negative in each list, with gaps.
 */
const forests = fc
  .integer({ min: 1, max: 4 })
  .chain((cap) =>
    fc
      .array(fc.tuple(fc.nat(), fc.nat({ max: 2 })), { maxLength: 12 })
      .map((picks) => {
        const records: Row[] = []
        const depths = new Map<number, number>()
        const next = new Map<number | null, number>()
        picks.forEach(([pick, gap], at) => {
          const parents: (number | null)[] = [
            null,
            ...records
              .filter((record) => (depths.get(record.id) ?? cap) < cap)
              .map((record) => record.id),
          ]
          const parent = parents[pick % parents.length]
          const position = (next.get(parent) ?? 0) + gap
          next.set(parent, position + 1)
          const id = at + 1
          depths.set(id, parent === null ? 1 : (depths.get(parent) ?? 0) + 1)
          records.push(row(id, parent, position))
        })
        return { records, cap }
      })
  )
  .filter(({ records }) => records.length > 0)

/** A forest, a record of it, a new parent and any index. */
const treeMoves = forests.chain(({ records, cap }) =>
  fc.record({
    records: fc.constant(records),
    cap: fc.constant(cap),
    id: fc.constantFrom(...records.map((record) => record.id)),
    parentId: fc.oneof(
      fc.constant(null),
      fc.constantFrom(...records.map((record) => record.id)),
      fc.integer({ min: 1_000, max: 1_005 })
    ),
    index: fc.integer({ min: -3, max: 15 }),
  })
)

/**
 * The ancestors of a record, from its parent up, by a walk of its own: the
 * oracle of the properties, on a forest without cycles.
 *
 * @param records - the forest.
 * @param id - the record.
 * @returns the ancestors' ids.
 */
function ancestors(records: readonly Row[], id: number): number[] {
  const way: number[] = []
  let parent = records.find((record) => record.id === id)?.parent_id ?? null
  while (parent !== null) {
    way.push(parent)
    const current = parent
    parent = records.find((record) => record.id === current)?.parent_id ?? null
  }
  return way
}

describe("moves in arbitrary forests", () => {
  it("never yield a cycle or a depth over the cap, and leave every list dense", () => {
    fc.assert(
      fc.property(treeMoves, ({ records, cap, id, parentId, index }) => {
        const moved = moveInTree(records, id, parentId, index, cap)
        if (moved === undefined) {
          return
        }
        for (const record of moved) {
          const depth = depthOf(moved, record.id)
          expect(depth).toBeDefined()
          expect(depth).toBeLessThanOrEqual(cap)
        }
        for (const parent of [
          parentId,
          records.find((each) => each.id === id)?.parent_id ?? null,
        ]) {
          expect(
            moved
              .filter((each) => each.parent_id === parent)
              .map((each) => each.position)
              .sort((a, b) => a - b)
          ).toEqual(
            moved
              .filter((each) => each.parent_id === parent)
              .map((_, position) => position)
          )
        }
      })
    )
  })

  it("refuse exactly what the rules give, from the ancestors alone", () => {
    fc.assert(
      fc.property(treeMoves, ({ records, cap, id, parentId, index }) => {
        const record = records.find((each) => each.id === id)
        const { refusal } = planTreeMove(records, id, parentId, index, cap)
        let expected: TreeMoveRefusal | undefined
        if (record?.parent_id !== parentId && parentId !== null) {
          const below = records.filter((each) =>
            ancestors(records, each.id).includes(id)
          )
          const levels =
            Math.max(
              0,
              ...below.map(
                (each) =>
                  ancestors(records, each.id).length -
                  ancestors(records, id).length
              )
            ) + 1
          if (!records.some((each) => each.id === parentId)) {
            expected = "unknown_parent"
          } else if (
            parentId === id ||
            ancestors(records, parentId).includes(id)
          ) {
            expected = "cycle"
          } else if (ancestors(records, parentId).length + 1 + levels > cap) {
            expected = "max_depth"
          }
        }
        expect(refusal).toBe(expected)
      })
    )
  })

  it("offer only button targets that the server takes and that move the record", () => {
    fc.assert(
      fc.property(forests, ({ records, cap }) => {
        for (const record of records) {
          const moves = nodeMoves(records, record, cap)
          const at = siblingsOf(records, record).indexOf(record)
          for (const target of Object.values(moves)) {
            const outcome = planTreeMove(
              records,
              record.id,
              target.parentId,
              target.index,
              cap
            )
            expect(outcome.refusal).toBeUndefined()
            // To another list, or to another place in its own; its stored
            // position may stay where a gap was.
            expect(
              outcome.plan?.reparented === true ||
                outcome.plan?.order.indexOf(record.id) !== at
            ).toBe(true)
          }
        }
      })
    )
  })
})
