// @vitest-environment node
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { barLengths, type BarRow } from "./figures"

/**
 * Rows with these numbers.
 *
 * @param values - the numbers.
 * @returns one row for each.
 */
function rows(...values: number[]): BarRow[] {
  return values.map((value, index) => ({
    key: index,
    name: `${String(index)}.`,
    value,
  }))
}

describe("barLengths", () => {
  it.each([
    [rows(), []],
    [rows(0, 0), [0, 0]],
    [rows(3), [100]],
    [rows(1, 4, 0, 2), [25, 100, 0, 50]],
  ])("of %j are %j percent", (input, expected) => {
    expect(barLengths(input)).toEqual(expected)
  })

  it("are in proportion to the numbers, from nothing to the whole width", () => {
    fc.assert(
      fc.property(
        fc.array(fc.integer({ min: 0, max: 100_000 }), { minLength: 1 }),
        (values) => {
          const lengths = barLengths(rows(...values))
          const most = Math.max(...values)
          expect(lengths).toHaveLength(values.length)
          values.forEach((value, index) => {
            const length = lengths[index]
            expect(length).toBeGreaterThanOrEqual(0)
            expect(length).toBeLessThanOrEqual(100)
            expect(length === 0).toBe(value === 0)
            expect(length === 100).toBe(value === most && most > 0)
          })
        }
      )
    )
  })
})
