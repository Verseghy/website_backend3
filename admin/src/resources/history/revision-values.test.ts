/**
 * What a revision puts into the edit form, which kept fields it would have
 * changed (`./revision-values.ts`; ADR 0011 §4, ADR 0063), and which of its
 * rich-text bodies the server refused, with why (research: DECISIONS R70
 * (D327)).
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import type { ContentRefusal } from "@/bindings/ContentRefusal"
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"

import {
  isRefusedField,
  keptChanges,
  refusedReasons,
  revisionValues,
} from "./revision-values"

/** A few field names, so that kept and loaded names meet often. */
const NAME = fc.constantFrom(
  "title",
  "published",
  "featured",
  "label_ids",
  "author_id"
)

/** The value of a field: a switch, a text, an id, a list of ids or nothing. */
const VALUE = fc.oneof(
  fc.boolean(),
  fc.string(),
  fc.integer(),
  fc.array(fc.integer({ min: 1, max: 9 })),
  fc.constant(null)
)

/** A revision's fields, each name once, as the server sends them. */
const FIELDS = fc.uniqueArray(
  fc.record({
    name: NAME,
    value: VALUE,
    purged_ids: fc.array(fc.integer({ min: 1, max: 9 }), { maxLength: 2 }),
  }),
  { selector: ({ name }) => name }
) satisfies fc.Arbitrary<RevisionFieldResponse[]>

/** The names that a form keeps. */
const KEPT = fc.uniqueArray(NAME)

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

  it("takes a rich-text field's display copy as the very text the server sent", () => {
    // The server sends a body as its sanitised display copy (editor.md
    // §12.4), `""` for one that the sanitiser refused and `null` for none.
    const copy = '<p>Hír <a href="https://example.org/">itt</a></p>'
    for (const value of [copy, "", null]) {
      const { values, droppedFrom } = revisionValues([
        { name: "title", value: "Hírek", purged_ids: [] },
        { name: "content", value, purged_ids: [] },
      ])
      expect(values.get("content")).toBe(value)
      expect(droppedFrom).toEqual([])
    }
    // A form that keeps the body leaves it out like any other kept field.
    const kept = revisionValues(
      [{ name: "content", value: copy, purged_ids: [] }],
      ["content"]
    )
    expect(kept.values.has("content")).toBe(false)
  })

  it("leaves out the fields that the form keeps, a purged id's too", () => {
    const { values, droppedFrom } = revisionValues(
      [
        { name: "title", value: "Hírek", purged_ids: [] },
        { name: "published", value: true, purged_ids: [] },
        { name: "owner_id", value: 7, purged_ids: [7] },
      ],
      ["published", "owner_id", "unknown"]
    )
    expect([...values]).toEqual([["title", "Hírek"]])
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

  it("gives a value to exactly the fields that are not kept, in order", () => {
    fc.assert(
      fc.property(FIELDS, KEPT, (fields, kept) => {
        const { values, droppedFrom } = revisionValues(fields, kept)
        const loaded = fields
          .map(({ name }) => name)
          .filter((name) => !kept.includes(name))
        expect([...values.keys()]).toEqual(loaded)
        for (const name of droppedFrom) {
          expect(loaded).toContain(name)
        }
      })
    )
  })

  it("keeps nothing out by default", () => {
    fc.assert(
      fc.property(FIELDS, (fields) => {
        expect(revisionValues(fields)).toEqual(revisionValues(fields, []))
        expect(revisionValues(fields).values.size).toBe(fields.length)
      })
    )
  })
})

describe("keptChanges", () => {
  const fields: RevisionFieldResponse[] = [
    { name: "title", value: "Régi", purged_ids: [] },
    { name: "featured", value: true, purged_ids: [] },
    { name: "published", value: false, purged_ids: [] },
    { name: "label_ids", value: [2, 5], purged_ids: [] },
  ]

  it("names the kept fields whose value differs from the form's, in the form's order", () => {
    const current = { title: "Új", featured: false, published: true }
    expect(keptChanges(fields, ["published", "featured"], current)).toEqual([
      "published",
      "featured",
    ])
    expect(keptChanges(fields, ["featured", "published"], current)).toEqual([
      "featured",
      "published",
    ])
  })

  it("names no kept field that the revision does not have", () => {
    expect(keptChanges(fields, ["unknown", "featured"], {})).toEqual([
      "featured",
    ])
  })

  it("names none that agrees, compares lists by their items, and leaves the others alone", () => {
    expect(
      keptChanges(fields, ["published", "featured", "label_ids"], {
        title: "Új",
        featured: true,
        published: false,
        label_ids: [2, 5],
      })
    ).toEqual([])
    expect(keptChanges(fields, ["label_ids"], { label_ids: [5, 2] })).toEqual([
      "label_ids",
    ])
  })

  it("names nothing when the form keeps nothing", () => {
    expect(keptChanges(fields, [], {})).toEqual([])
  })

  it("names only kept fields of the revision, in the form's order, and every one that differs", () => {
    fc.assert(
      fc.property(
        FIELDS,
        KEPT,
        fc.dictionary(NAME, VALUE),
        (fields, kept, current) => {
          const named = keptChanges(fields, kept, current)
          const revision = new Map(
            fields.map(({ name, value }) => [name, value])
          )
          expect(named).toEqual(
            kept.filter(
              (name) =>
                revision.has(name) &&
                JSON.stringify(revision.get(name)) !==
                  JSON.stringify(current[name])
            )
          )
        }
      )
    )
  })

  it("names nothing for a form that already holds the revision's values", () => {
    fc.assert(
      fc.property(FIELDS, KEPT, (fields, kept) => {
        const current = Object.fromEntries(
          fields.map(({ name, value }) => [name, value])
        )
        expect(keptChanges(fields, kept, current)).toEqual([])
      })
    )
  })
})

/** Every refusal that the server names (`ContentRefusal`). */
const REFUSAL = fc.constantFrom<ContentRefusal>(
  "content_too_large",
  "content_too_deep",
  "content_not_normalisable",
  "invariant_violated"
)

/** A revision's fields, some of them with a refused body. */
const MARKED_FIELDS = fc.uniqueArray(
  fc.record(
    {
      name: NAME,
      value: VALUE,
      purged_ids: fc.constant([]),
      refusal: REFUSAL,
    },
    { requiredKeys: ["name", "value", "purged_ids"] }
  ),
  { selector: ({ name }) => name }
) satisfies fc.Arbitrary<RevisionFieldResponse[]>

describe("refusedReasons", () => {
  it("names the reason of a body that the server refused, beside its empty copy", () => {
    // The server sends a refused body as `""` with the reason beside it
    // (research: DECISIONS R70 (D327)).
    expect(
      refusedReasons([
        { name: "title", value: "Hírek", purged_ids: [] },
        {
          name: "content",
          value: "",
          purged_ids: [],
          refusal: "content_too_deep",
        },
      ])
    ).toEqual(["content_too_deep"])
  })

  it("names nothing for a body that was served, an empty one or none", () => {
    for (const value of ["<p>Hír</p>", "", null]) {
      expect(
        refusedReasons([
          { name: "title", value: "Hírek", purged_ids: [] },
          { name: "content", value, purged_ids: [] },
        ])
      ).toEqual([])
    }
    expect(refusedReasons([])).toEqual([])
  })

  it("names each reason once, in the order of the fields", () => {
    expect(
      refusedReasons([
        { name: "a", value: "", purged_ids: [], refusal: "content_too_large" },
        { name: "b", value: "", purged_ids: [], refusal: "invariant_violated" },
        { name: "c", value: "", purged_ids: [], refusal: "content_too_large" },
      ])
    ).toEqual(["content_too_large", "invariant_violated"])
  })

  it("names exactly the reasons that the fields carry, and loads them as sent", () => {
    fc.assert(
      fc.property(MARKED_FIELDS, (fields) => {
        const reasons = refusedReasons(fields)
        const carried = fields.flatMap(({ refusal }) =>
          refusal === undefined ? [] : [refusal]
        )
        expect(new Set(reasons)).toEqual(new Set(carried))
        expect(reasons.length).toBe(new Set(carried).size)
        // The mark changes nothing that the revision puts into the form.
        expect(revisionValues(fields)).toEqual(
          revisionValues(
            fields.map(({ name, value, purged_ids }) => ({
              name,
              value,
              purged_ids,
            }))
          )
        )
      })
    )
  })
})

describe("isRefusedField", () => {
  it("is true for the field that carries a refusal beside its empty copy", () => {
    // The body editor asks nothing more of this `""` once the panel's
    // question was confirmed (research: DECISIONS R70 (D327)).
    const fields: RevisionFieldResponse[] = [
      { name: "title", value: "Hírek", purged_ids: [] },
      {
        name: "content",
        value: "",
        purged_ids: [],
        refusal: "content_too_deep",
      },
    ]
    expect(isRefusedField(fields, "content")).toBe(true)
    expect(isRefusedField(fields, "title")).toBe(false)
  })

  it("is false for a body that was served, an empty one or none, and for a field that the revision lacks", () => {
    for (const value of ["<p>Hír</p>", "", null]) {
      expect(
        isRefusedField([{ name: "content", value, purged_ids: [] }], "content")
      ).toBe(false)
    }
    expect(isRefusedField([], "content")).toBe(false)
    expect(
      isRefusedField(
        [
          {
            name: "title",
            value: "",
            purged_ids: [],
            refusal: "content_too_large",
          },
        ],
        "content"
      )
    ).toBe(false)
  })

  it("agrees with the fields: a field is refused exactly when it carries a reason", () => {
    fc.assert(
      fc.property(MARKED_FIELDS, NAME, (fields, name) => {
        const field = fields.find((candidate) => candidate.name === name)
        expect(isRefusedField(fields, name)).toBe(field?.refusal !== undefined)
        // A refused field's reason is among the revision's.
        if (field?.refusal !== undefined) {
          expect(refusedReasons(fields)).toContain(field.refusal)
        }
      })
    )
  })
})
