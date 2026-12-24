import { describe, expect, it, vi } from "vitest"

import {
  onBodyChanges,
  parseBodyChanges,
  reportBodyChanges,
  type BodyChanges,
} from "./body-changes"

/** A save's changes. */
const SAVED: BodyChanges = {
  resource: "posts",
  record: { id: 7, version: "2026-12-20T10:00:00.000001Z" },
  changes: [{ rule: "element_removed", count: 2 }],
}

describe("parseBodyChanges", () => {
  it("reads the counts of the rules, in the server's order", () => {
    expect(
      parseBodyChanges({
        content: "<p>x</p>",
        rules: [
          { rule: "element_removed", count: 2 },
          // A newer server's rule is kept: something was changed.
          { rule: "a_new_rule", count: 1 },
        ],
        removals: [
          {
            rule: "element_removed",
            element: "svg",
            attribute: null,
            count: 2,
          },
        ],
      })
    ).toEqual([
      { rule: "element_removed", count: 2 },
      { rule: "a_new_rule", count: 1 },
    ])
  })

  it.each([
    ["no canary", undefined],
    ["a null", null],
    ["a text", "<p>x</p>"],
    ["a canary without rules", { content: "<p>x</p>" }],
    ["rules that are no list", { content: "", rules: { rule: "x", count: 1 } }],
    ["no rule", { content: "", rules: [], removals: [] }],
  ])("reads %s as no change", (_name, normalized) => {
    expect(parseBodyChanges(normalized)).toEqual([])
  })

  it("leaves out an entry that is no rule with a positive count", () => {
    expect(
      parseBodyChanges({
        rules: [
          null,
          "element_removed",
          { rule: 5, count: 1 },
          { rule: "element_removed" },
          { rule: "element_removed", count: 0 },
          { rule: "element_removed", count: -1 },
          { rule: "element_removed", count: 1.5 },
          { rule: "comment_removed", count: 1 },
        ],
      })
    ).toEqual([{ rule: "comment_removed", count: 1 }])
  })
})

describe("reportBodyChanges", () => {
  it("tells every listener once, until it ends", () => {
    const [first, second] = [vi.fn(), vi.fn()]
    const endFirst = onBodyChanges(first)
    const endSecond = onBodyChanges(second)
    reportBodyChanges(SAVED)
    expect(first).toHaveBeenCalledExactlyOnceWith(SAVED)
    expect(second).toHaveBeenCalledExactlyOnceWith(SAVED)
    endFirst()
    reportBodyChanges(SAVED)
    expect(first).toHaveBeenCalledOnce()
    expect(second).toHaveBeenCalledTimes(2)
    endSecond()
  })

  it("keeps nothing for a listener that comes later", () => {
    reportBodyChanges(SAVED)
    const later = vi.fn()
    onBodyChanges(later)()
    expect(later).not.toHaveBeenCalled()
  })

  it("tells of a change that no rule counted", () => {
    const listener = vi.fn()
    const end = onBodyChanges(listener)
    reportBodyChanges({ ...SAVED, changes: [] })
    end()
    expect(listener).toHaveBeenCalledExactlyOnceWith({ ...SAVED, changes: [] })
  })
})
