// @vitest-environment node
/**
 * The keys of a list input's rows (`kept-rows.ts`), by what react-hook-form
 * does with its ids when a row is added, moved or taken out, and when the list
 * is set as a whole. What the keys do for the focus is tested in browsers
 * (`site-settings/SiteSettingsPage.browser.test.tsx`).
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { keepRows, type KeptRow } from "./kept-rows"

/**
 * Renders a list again and again.
 *
 * @param renders - the ids of the rows at each render, in their order.
 * @returns the keys of the rows at the last one.
 */
const keysAfter = (...renders: readonly (readonly string[])[]) =>
  renders.reduce<readonly KeptRow[]>(keepRows, []).map(({ key }) => key)

describe("keepRows", () => {
  it("keys a new list by its ids", () => {
    expect(keysAfter(["a", "b", "c"])).toEqual(["a", "b", "c"])
    expect(keysAfter([], ["a"])).toEqual(["a"])
  })

  it.each([
    ["taken out", ["a", "c"], ["a", "c"]],
    ["added at the end", ["a", "b", "c", "d"], ["a", "b", "c", "d"]],
    ["added at the start", ["d", "a", "b", "c"], ["d", "a", "b", "c"]],
    ["moved", ["a", "c", "b"], ["a", "c", "b"]],
    ["taken out, all of them", [], []],
  ])("lets every key follow its row when one is %s", (_what, ids, keys) => {
    expect(keysAfter(["a", "b", "c"], ids)).toEqual(keys)
  })

  it.each([
    ["as many rows", ["x", "y", "z"], ["a", "b", "c"]],
    ["fewer rows", ["x", "y"], ["a", "b"]],
    ["more rows", ["x", "y", "z", "w"], ["a", "b", "c", "w"]],
  ])("goes by the place when the list is set to %s", (_what, ids, keys) => {
    expect(keysAfter(["a", "b", "c"], ids)).toEqual(keys)
  })

  it("keeps the keys through a save: rows changed, then the list set twice, then changed again", () => {
    expect(
      keysAfter(
        ["a", "b", "c"],
        // The first is taken out, one is added, and moved up.
        ["b", "c"],
        ["b", "c", "d"],
        ["b", "d", "c"],
        // The answer, and ra-core's own reset.
        ["1", "2", "3"],
        ["4", "5", "6"],
        // The second is taken out.
        ["4", "6"]
      )
    ).toEqual(["b", "c"])
  })

  it("returns the same rows for the same ids", () => {
    const rows = keepRows([], ["a", "b"])
    expect(keepRows(rows, ["a", "b"])).toBe(rows)
  })

  it("never gives two rows one key, and never lets a row that is still there change its key", () => {
    // Each step either edits the list, by the places of the rows that stay in
    // their new order and by how many are new, or sets it as a whole.
    const step = fc.oneof(
      fc.record({
        kind: fc.constant("edit" as const),
        order: fc.array(fc.nat({ max: 5 }), { maxLength: 6 }),
        added: fc.nat({ max: 2 }),
      }),
      fc.record({ kind: fc.constant("set" as const), rows: fc.nat({ max: 6 }) })
    )
    fc.assert(
      fc.property(fc.array(step, { maxLength: 12 }), (steps) => {
        let next = 0
        const fresh = (count: number) =>
          Array.from({ length: count }, () => `id${String(next++)}`)
        let rows = keepRows([], fresh(3))
        for (const change of steps) {
          const old = rows
          const ids =
            change.kind === "set"
              ? fresh(change.rows)
              : [
                  ...new Set(
                    change.order.flatMap((place) => old[place]?.id ?? [])
                  ),
                  ...fresh(change.added),
                ]
          rows = keepRows(old, ids)
          expect(rows.map(({ id }) => id)).toEqual(ids)
          expect(new Set(rows.map(({ key }) => key)).size).toBe(ids.length)
          for (const { id, key } of old) {
            const now = rows.find((row) => row.id === id)
            expect(now?.key ?? key).toBe(key)
          }
        }
      })
    )
  })
})
