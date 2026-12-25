// @vitest-environment node
/**
 * The pure part of the tree's drag and drop (`./tree-drop.ts`, ADR 0018
 * §3.4): the place that a pointer's height means on rows that may take a
 * child, on rows at the depth cap, on open and closed ones, between rows and
 * below them; the parent and the index of a drop at every kind of place,
 * above all down within one list, where the index is counted without the
 * dragged record; the drops that change nothing; the refused ones; and a
 * record or a place that has left the tree. Every case of the shared file
 * `tests/fixtures/menu_move_cases.json` is dropped as well, at each place
 * that means its move, and must give the file's order or refusal; and over
 * arbitrary forests a drop always lands where its mark was.
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { readMoveCases, readTreeMoveCases } from "@/test/move-cases"

import { dropPlaceAt, planDrop, type DropPlace, type RowBox } from "./tree-drop"
import { buildTree, treeKey, type TreeRecord } from "./tree-model"
import { checkNewParent, childrenOf, moveInTree } from "./tree-moves"

/**
 * A record.
 *
 * @param id - its id.
 * @param parent_id - its parent's id, or `null`.
 * @param position - its stored position.
 * @returns the record.
 */
const row = (
  id: number,
  parent_id: number | null,
  position: number
): TreeRecord => ({ id, parent_id, position })

/** 1 with 10, 11 and 12 in it, 2 with 20 in it, and 3, which is empty. */
const MENU: readonly TreeRecord[] = [
  row(1, null, 0),
  row(2, null, 1),
  row(3, null, 2),
  row(10, 1, 0),
  row(11, 1, 1),
  row(12, 1, 2),
  row(20, 2, 0),
]

/** The menu's cap. */
const CAP = 2

const before = (id: number): DropPlace => ({ zone: "before", key: `${id}` })
const after = (id: number): DropPlace => ({ zone: "after", key: `${id}` })
const inside = (id: number): DropPlace => ({ zone: "inside", key: `${id}` })
const END: DropPlace = { zone: "end" }

/**
 * The ids of a parent's children in their order.
 *
 * @param records - the records.
 * @param parentId - the parent, or `null`.
 * @returns the ids.
 */
const idsIn = (records: readonly TreeRecord[], parentId: number | null) =>
  childrenOf(records, parentId).map(({ id }) => id)

/**
 * Drops a record and applies the move, as the tree shows it.
 *
 * @param records - the records.
 * @param held - the dragged record's id.
 * @param place - where it is dropped.
 * @param maxDepth - the cap.
 * @returns the records after the drop.
 */
function dropped(
  records: readonly TreeRecord[],
  held: number,
  place: DropPlace,
  maxDepth: number | undefined
) {
  const outcome = planDrop(records, `${held}`, place, maxDepth)
  if (outcome?.kind !== "move") {
    throw new Error(`no move, but ${JSON.stringify(outcome)}`)
  }
  const { parentId, index } = outcome.to
  const moved = moveInTree(records, held, parentId, index, maxDepth)
  if (moved === undefined) {
    throw new Error("the rules refuse the move that the drop named")
  }
  return moved
}

describe("dropPlaceAt", () => {
  /** Rows of 40 pixels from 100 down, in the order of the keys. */
  const rowsOf = (...ids: number[]): RowBox[] =>
    ids.map((id, at) => ({ key: `${id}`, top: 100 + at * 40, height: 40 }))
  const ALL = rowsOf(1, 10, 11, 12, 2, 20, 3)
  const tree = buildTree(MENU)
  const at = (
    y: number,
    rows = ALL,
    open = true,
    cap: number | undefined = CAP
  ) => dropPlaceAt(rows, y, tree, () => open, cap)

  it("is before, inside and after a row that may take a child, a quarter each at its edges", () => {
    // 3 is the last row, 340 to 380, on the top level and empty.
    expect(at(340)).toEqual(before(3))
    expect(at(349)).toEqual(before(3))
    expect(at(350)).toEqual(inside(3))
    expect(at(369)).toEqual(inside(3))
    expect(at(370)).toEqual(after(3))
    expect(at(379)).toEqual(after(3))
  })

  it("is only before and after a row at the depth cap, half each", () => {
    // 11, 180 to 220, is on the second of two levels.
    expect(at(180)).toEqual(before(11))
    expect(at(199)).toEqual(before(11))
    expect(at(200)).toEqual(after(11))
    expect(at(219)).toEqual(after(11))
    // Without the cap it may take a child like any other.
    expect(dropPlaceAt(ALL, 200, tree, () => true, undefined)).toEqual(
      inside(11)
    )
  })

  it("is before the first child just below an open row, and after a closed one", () => {
    // 1, 100 to 140, with 10 under it.
    expect(at(135)).toEqual(before(10))
    expect(at(135, rowsOf(1, 2, 3), false)).toEqual(after(1))
  })

  it("is the first row's upper edge above it, and the end below the last row", () => {
    expect(at(20)).toEqual(before(1))
    expect(at(380)).toEqual(END)
    expect(at(5000)).toEqual(END)
  })

  it("is after the upper one of two rows between them", () => {
    const apart: RowBox[] = [
      { key: "11", top: 0, height: 40 },
      { key: "12", top: 60, height: 40 },
    ]
    expect(at(50, apart)).toEqual(after(11))
  })

  it("is nowhere without rows, and on a row that the tree no longer has", () => {
    expect(at(100, [])).toBeUndefined()
    expect(at(110, rowsOf(99, 1))).toBeUndefined()
  })
})

describe("planDrop", () => {
  it.each([
    // Down within one list: the gap that the record leaves does not count.
    ["down by one", 10, after(11), 1, [11, 10, 12]],
    ["down by one, before the next but one", 10, before(12), 1, [11, 10, 12]],
    ["down to the end", 10, after(12), 2, [11, 12, 10]],
    ["up by one", 12, before(11), 1, [10, 12, 11]],
    ["up by one, after the one before that", 12, after(10), 1, [10, 12, 11]],
    ["up to the start", 12, before(10), 0, [12, 10, 11]],
    // Inside its own parent it goes last, as „Beljebb” puts one.
    ["to the end, inside its own parent", 10, inside(1), 2, [11, 12, 10]],
  ] as const)(
    "moves a record %s in its own list",
    (_name, held, place, index, order) => {
      expect(planDrop(MENU, `${held}`, place, CAP)).toEqual({
        kind: "move",
        to: { parentId: 1, index },
      })
      expect(idsIn(dropped(MENU, held, place, CAP), 1)).toEqual(order)
    }
  )

  it.each([
    ["into a list before a record", 10, before(20), 2, 0, [10, 20]],
    ["into a list after a record", 10, after(20), 2, 1, [20, 10]],
    ["last into a parent", 10, inside(2), 2, 1, [20, 10]],
    ["into an empty parent", 10, inside(3), 3, 0, [10]],
    ["from the top level into a parent", 3, inside(1), 1, 3, [10, 11, 12, 3]],
    ["from the top level into a list", 3, before(11), 1, 1, [10, 3, 11, 12]],
    ["to the top level before a record", 11, before(2), null, 1, [1, 11, 2, 3]],
    ["to the top level after a record", 11, after(3), null, 3, [1, 2, 3, 11]],
    ["to the end of the top level", 11, END, null, 3, [1, 2, 3, 11]],
  ] as const)(
    "moves a record %s",
    (_name, held, place, parentId, index, order) => {
      expect(planDrop(MENU, `${held}`, place, CAP)).toEqual({
        kind: "move",
        to: { parentId, index },
      })
      expect(idsIn(dropped(MENU, held, place, CAP), parentId)).toEqual(order)
    }
  )

  it("moves a record with children along the top level, also to its end", () => {
    expect(idsIn(dropped(MENU, 1, before(3), CAP), null)).toEqual([2, 1, 3])
    expect(idsIn(dropped(MENU, 1, END, CAP), null)).toEqual([2, 3, 1])
    expect(idsIn(dropped(MENU, 1, END, CAP), 1)).toEqual([10, 11, 12])
  })

  it.each([
    ["before itself", 11, before(11)],
    ["after itself", 11, after(11)],
    ["after the one above it", 11, after(10)],
    ["before the one below it", 11, before(12)],
    ["inside its own parent, where it is last", 12, inside(1)],
    ["at the end, where it is last", 3, END],
  ] as const)("leaves a record %s where it is", (_name, held, place) => {
    expect(planDrop(MENU, `${held}`, place, CAP)).toEqual({ kind: "stay" })
  })

  it("leaves a record at its own place also when the stored positions have gaps", () => {
    const gaps = [row(1, null, 3), row(2, null, 7), row(3, null, 9)]
    expect(planDrop(gaps, "2", after(1), CAP)).toEqual({ kind: "stay" })
    expect(planDrop(gaps, "2", after(3), CAP)).toEqual({
      kind: "move",
      to: { parentId: null, index: 2 },
    })
  })

  it.each([
    ["a record with children inside another", 1, inside(2), "max_depth"],
    ["a record with children beside a child", 1, after(20), "max_depth"],
    ["a record inside itself", 1, inside(1), "cycle"],
    ["a record beside one of its own", 1, before(11), "cycle"],
    ["a record under one at the cap", 3, inside(10), "max_depth"],
  ] as const)("refuses %s", (_name, held, place, refusal) => {
    expect(planDrop(MENU, `${held}`, place, CAP)).toEqual({
      kind: "refused",
      refusal,
    })
  })

  it("takes any depth without a cap", () => {
    expect(planDrop(MENU, "1", inside(20), undefined)).toEqual({
      kind: "move",
      to: { parentId: 20, index: 0 },
    })
  })

  it("does nothing once the record or the place has left the tree", () => {
    expect(planDrop(MENU, "99", before(1), CAP)).toBeUndefined()
    expect(planDrop(MENU, "99", END, CAP)).toBeUndefined()
    expect(planDrop(MENU, "10", before(99), CAP)).toBeUndefined()
    expect(planDrop(MENU, "10", inside(99), CAP)).toBeUndefined()
  })

  it("refuses a place beside a row whose own parent is not in the tree", () => {
    // 5 is shown on the top level, but is not there: its parent is 99.
    const records = [...MENU, row(5, 99, 0)]
    expect(planDrop(records, "10", after(5), CAP)).toEqual({
      kind: "refused",
      refusal: "unknown_parent",
    })
  })
})

/**
 * Every place that means an index among a parent's other children: beside
 * the neighbour on either side, and inside the parent, or the end of the top
 * level, for the last index.
 *
 * @param records - the records.
 * @param held - the dragged record's id.
 * @param parentId - the parent, or `null` for the top level.
 * @param index - the index that a request names; clamped as the server does.
 * @returns the places.
 */
function placesFor(
  records: readonly TreeRecord[],
  held: number,
  parentId: number | null,
  index: number
): DropPlace[] {
  const others = idsIn(records, parentId).filter((id) => id !== held)
  const at = Math.min(Math.max(index, 0), others.length)
  const places: DropPlace[] = []
  if (at > 0) {
    places.push(after(Number(others[at - 1])))
  }
  if (at < others.length) {
    places.push(before(Number(others[at])))
  } else {
    places.push(parentId === null ? END : inside(parentId))
  }
  return places
}

describe("the shared move cases, dropped", () => {
  const siblingCases = readMoveCases().filter(({ order }) => order !== null)
  const treeCases = readTreeMoveCases().filter(
    ({ refusal }) => refusal !== "not_found" && refusal !== "unknown_parent"
  )

  it("are many", () => {
    expect(siblingCases.length).toBeGreaterThan(10)
    expect(treeCases.length).toBeGreaterThan(10)
  })

  it.each(siblingCases.map((each) => [each.name, each] as const))(
    "%s",
    (_name, { siblings, move, order }) => {
      const now = [...siblings].sort((a, b) => a.position - b.position)
      const records = siblings.map(({ id, position }) =>
        row(id, null, position)
      )
      for (const place of placesFor(records, move.id, null, move.index)) {
        const outcome = planDrop(records, `${move.id}`, place, undefined)
        if (now.every(({ id }, at) => id === order?.[at])) {
          // The same order: a drop asks for nothing, also over gaps.
          expect(outcome).toEqual({ kind: "stay" })
        } else {
          expect(
            idsIn(dropped(records, move.id, place, undefined), null)
          ).toEqual(order)
        }
      }
    }
  )

  it.each(treeCases.map((each) => [each.name, each] as const))(
    "%s",
    (_name, { nodes, move, max_depth, refusal, order, left }) => {
      const cap = max_depth ?? undefined
      const from = nodes.find(({ id }) => id === move.id)?.parent_id ?? null
      const places = placesFor(nodes, move.id, move.parentId, move.index)
      expect(places.length).toBeGreaterThan(0)
      for (const place of places) {
        const outcome = planDrop(nodes, `${move.id}`, place, cap)
        if (refusal !== null) {
          expect(outcome).toEqual({ kind: "refused", refusal })
        } else if (outcome?.kind === "stay") {
          expect(move.parentId).toBe(from)
          expect(idsIn(nodes, from)).toEqual(order)
        } else {
          const moved = dropped(nodes, move.id, place, cap)
          expect(idsIn(moved, move.parentId)).toEqual(order)
          if (move.parentId !== from) {
            expect(idsIn(moved, from)).toEqual(left)
          }
        }
      }
    }
  )
})

describe("a drop in any forest", () => {
  /** Up to twelve records, each under an earlier one or on the top level. */
  const forests = fc
    .array(fc.nat(), { minLength: 1, maxLength: 12 })
    .map((picks) => {
      const counts = new Map<number | null, number>()
      return picks.map((pick, at) => {
        const choice = pick % (at + 1)
        const parent = choice === 0 ? null : choice
        const position = counts.get(parent) ?? 0
        counts.set(parent, position + 1)
        return row(at + 1, parent, position)
      })
    })
  const drops = forests.chain((records) => {
    const id = fc.constantFrom(...records.map((record) => Number(record.id)))
    return fc.record({
      records: fc.constant(records),
      held: id,
      place: fc.oneof(
        fc.constant(END),
        fc
          .tuple(fc.constantFrom("before", "after", "inside"), id)
          .map(([zone, at]): DropPlace => ({ zone, key: `${at}` }))
      ),
      cap: fc.option(fc.integer({ min: 1, max: 4 }), { nil: undefined }),
    })
  })

  it("puts the record where the mark was, and is refused only by the rules of a new parent", () => {
    fc.assert(
      fc.property(drops, ({ records, held, place, cap }) => {
        const outcome = planDrop(records, `${held}`, place, cap)
        const own = records[held - 1].parent_id
        const at =
          place.zone === "end"
            ? undefined
            : records.find(({ id }) => treeKey(id) === place.key)
        const parentId =
          place.zone === "inside" ? (at?.id ?? null) : (at?.parent_id ?? null)
        const refusal =
          parentId === own
            ? undefined
            : checkNewParent(records, held, parentId, cap)
        if (refusal !== undefined) {
          expect(outcome).toEqual({ kind: "refused", refusal })
          return
        }
        const moved =
          outcome?.kind === "stay"
            ? records
            : dropped(records, held, place, cap)
        const list = idsIn(moved, parentId === null ? null : Number(parentId))
        const mine = list.indexOf(held)
        expect(mine).not.toBe(-1)
        if (place.zone === "end" || place.zone === "inside") {
          expect(mine).toBe(list.length - 1)
        } else if (Number(at?.id) !== held) {
          const neighbour = list[mine + (place.zone === "before" ? 1 : -1)]
          expect(neighbour).toBe(at?.id)
        }
      })
    )
  })
})
