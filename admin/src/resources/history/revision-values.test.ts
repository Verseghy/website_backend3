/** What a revision puts into the edit form (`./revision-values.ts`). */
import { describe, expect, it } from "vitest"

import { revisionValues } from "./revision-values"

describe("revisionValues", () => {
  it("takes every field as the revision has it", () => {
    const { values, droppedFrom } = revisionValues([
      { name: "title", value: "Hírek", purged_ids: [] },
      { name: "author_id", value: null, purged_ids: [] },
      { name: "label_ids", value: [3, 1], purged_ids: [] },
    ])
    expect([...values]).toEqual([
      ["title", "Hírek"],
      ["author_id", null],
      ["label_ids", [3, 1]],
    ])
    expect(droppedFrom).toEqual([])
  })

  it("drops the ids of purged rows, and keeps the order of the others", () => {
    const { values, droppedFrom } = revisionValues([
      { name: "dish_ids", value: [9, 4, 8, 2, 9, 3], purged_ids: [8, 9] },
      { name: "author_id", value: 7, purged_ids: [7] },
      { name: "label_ids", value: [5], purged_ids: [5] },
      { name: "position", value: 9, purged_ids: [] },
    ])
    expect([...values]).toEqual([
      ["dish_ids", [4, 2, 3]],
      ["author_id", null],
      ["label_ids", []],
      ["position", 9],
    ])
    expect(droppedFrom).toEqual(["dish_ids", "author_id", "label_ids"])
  })
})
