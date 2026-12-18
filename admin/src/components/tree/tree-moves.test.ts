// @vitest-environment node
/**
 * The pure moves of the tree (`./tree-moves.ts`, ADR 0018 §3.3, §3.4): the
 * shared move cases, `tests/fixtures/menu_move_cases.json`, which the Rust
 * test `tests/domain/menu_move_cases.rs` runs against the server's plan of a
 * move ("one shared JSON file of move cases runs in both test suites so the
 * two cannot drift"), the clamping, the places that the „Fel” and „Le”
 * buttons read, and a move of the flat records, with properties over
 * arbitrary lists.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { compareSiblings, treeKey, type TreeRecord } from "./tree-model"
import {
  insertionIndex,
  moveAmongSiblings,
  moveWithin,
  planMove,
  siblingPlaces,
  siblingsOf,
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
  expect(Object.keys(file).sort()).toEqual(["cases", "description"])
  expect(typeof file.description).toBe("string")
  expect(Array.isArray(file.cases)).toBe(true)
  return (file.cases as unknown[]).map(readCase)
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
      // The flat records move the same way, under any parent.
      const records = siblings.map(({ id, position }) => row(id, 7, position))
      const moved = moveAmongSiblings(records, move.id, move.index)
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

describe("moveAmongSiblings", () => {
  it("renumbers the record's list and leaves every other record as it was", () => {
    const moved = moveAmongSiblings(MENU, 12, 0)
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
    expect(moveAmongSiblings(MENU, 99, 0)).toBeUndefined()
  })

  it("returns the records unchanged for a move to the record's own place", () => {
    const moved = moveAmongSiblings(MENU, 2, 1)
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
        const moved = moveAmongSiblings(records, id, index)
        const plan = planMove(siblings, id, index)
        expect(moved).toBeDefined()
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
