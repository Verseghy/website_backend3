/**
 * The version that a save is based on, and the notes of the page's own saves
 * (`./stale-save.ts`, ADR 0064). How the write handlers send them is tested in
 * `./write-handlers.test.tsx`, and how a form shows a refusal in the forms'
 * tests, such as `src/resources/labels/LabelForm.test.tsx`. The test setup
 * forgets the notes before each test (`src/test/setup.ts`).
 */
import { HttpError } from "ra-core"
import { describe, expect, it } from "vitest"

import {
  SAVE_BASIS,
  SaveSteps,
  forgetOwnSaves,
  isRecordChanged,
  isVersion,
  noteOwnSave,
  ownVersion,
  readSaveBasis,
  withSaveBasis,
} from "./stale-save"

/** Versions of one record, in the order that they were saved. */
const [V1, V2, V3, V4] = [1, 2, 3, 4].map(
  (n) => `2026-11-30T08:00:00.00000${String(n)}Z`
)

describe("the basis of a save in its data", () => {
  it("reads back what withSaveBasis added, and leaves the values alone", () => {
    const values = { title: "Új", version: V1 }
    for (const basis of [
      { version: V1, overwrite: false },
      { version: V2, overwrite: true },
    ]) {
      const data = withSaveBasis(values, basis)
      expect(data).toEqual({ ...values, [SAVE_BASIS]: basis })
      expect(readSaveBasis(data)).toEqual(basis)
    }
    expect(values).toEqual({ title: "Új", version: V1 })
    // No field has its name: a field's name is `snake_case`.
    expect(SAVE_BASIS).not.toMatch(/^[a-z][a-z0-9_]*$/)
  })

  it.each([
    ["no data", undefined],
    ["data that is no object", SAVE_BASIS],
    ["values without a basis", { version: V1 }],
    ["a basis that is no object", { [SAVE_BASIS]: V1 }],
    ["a basis without a version", { [SAVE_BASIS]: { overwrite: false } }],
    ["an empty version", { [SAVE_BASIS]: { version: "", overwrite: false } }],
    ["no overwrite", { [SAVE_BASIS]: { version: V1 } }],
    [
      "an overwrite that is text",
      { [SAVE_BASIS]: { version: V1, overwrite: "1" } },
    ],
  ])("reads no basis from %s", (_what, data) => {
    expect(readSaveBasis(data)).toBeUndefined()
  })
})

describe("isVersion", () => {
  it.each([
    [V1, true],
    ["x", true],
    ["", false],
    [undefined, false],
    [null, false],
    [1_733_731_200, false],
    [new Date(), false],
  ])("takes %s for a version: %s", (value, expected) => {
    expect(isVersion(value)).toBe(expected)
  })
})

describe("isRecordChanged", () => {
  /** The envelope of a refusal with `code`. */
  const envelope = (code: string) => ({
    error: code,
    description: "d",
    field: null,
    params: {},
  })

  it("knows the server's refusal of a save over a newer version", () => {
    expect(
      isRecordChanged(
        new HttpError("errors.record_changed", 409, envelope("record_changed"))
      )
    ).toBe(true)
  })

  it.each([
    ["another 409", new HttpError("x", 409, envelope("label.name_taken"))],
    [
      "the code at another status",
      new HttpError("x", 422, envelope("record_changed")),
    ],
    ["a 409 without an envelope", new HttpError("x", 409, null)],
    ["an error that is no HttpError", new Error("record_changed")],
    ["no error", undefined],
  ])("takes %s for no such refusal", (_what, error) => {
    expect(isRecordChanged(error)).toBe(false)
  })
})

describe("the notes of the page's own saves", () => {
  it("follows a chain of its own saves to its end", () => {
    expect(ownVersion("/posts", 7, V1)).toBe(V1)
    noteOwnSave("/posts", 7, V1, V2)
    noteOwnSave("/posts", 7, V2, V3)
    expect(ownVersion("/posts", 7, V1)).toBe(V3)
    expect(ownVersion("/posts", 7, V2)).toBe(V3)
    // A version that no own save started from is someone else's, or newer.
    expect(ownVersion("/posts", 7, V4)).toBe(V4)
  })

  it("keeps the notes of each record apart", () => {
    noteOwnSave("/posts", 7, V1, V2)
    expect(ownVersion("/posts", 8, V1)).toBe(V1)
    expect(ownVersion("/authors", 7, V1)).toBe(V1)
  })

  it("forgets every note at a sign-in", () => {
    noteOwnSave("/posts", 7, V1, V2)
    forgetOwnSaves()
    expect(ownVersion("/posts", 7, V1)).toBe(V1)
  })

  it("never follows a chain that comes back round, nor notes a save that changed nothing", () => {
    noteOwnSave("/posts", 7, V1, V1)
    expect(ownVersion("/posts", 7, V1)).toBe(V1)
    noteOwnSave("/posts", 7, V1, V2)
    noteOwnSave("/posts", 7, V2, V1)
    expect(ownVersion("/posts", 7, V1)).toBe(V2)
  })

  it.each([
    ["a path without its slash", "posts", 7, V1, V2, /starting with "\/"/],
    ["an id that is no whole number", "/posts", 1.5, V1, V2, /positive whole/],
    ["an id below one", "/posts", 0, V1, V2, /positive whole/],
    ["an empty version", "/posts", 7, "", V2, /non-empty texts/],
  ])(
    "refuses a note with %s, which could never match a save",
    (_what, path, id, from, to, message) => {
      expect(() => noteOwnSave(path, id, from, to)).toThrow(message)
    }
  )
})

describe("SaveSteps", () => {
  it("bases each request on the one before it, and overwrites with the first stored one only", () => {
    const steps = new SaveSteps("/posts", 7, { version: V1, overwrite: true })
    const first = steps.next()
    expect(first).toEqual({ version: V1, overwrite: true })
    // Not stored yet: a refused request leaves the save as it was.
    expect(steps.next()).toEqual(first)
    steps.stored(first, V2)
    expect(steps.next()).toEqual({ version: V2 })
    steps.stored(steps.next(), V3)
    expect(steps.next()).toEqual({ version: V3 })
    // The next save of the same form, which still holds V1, starts there.
    expect(
      new SaveSteps("/posts", 7, { version: V1, overwrite: false }).next()
    ).toEqual({ version: V3 })
  })

  it("sends no overwrite when the editor did not choose it", () => {
    const steps = new SaveSteps("/labels", 3, { version: V1, overwrite: false })
    expect(steps.next()).toEqual({ version: V1 })
  })
})
