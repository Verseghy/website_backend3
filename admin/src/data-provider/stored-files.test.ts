/**
 * The table of the chosen files that the server stored (`./stored-files.ts`):
 * what a note gives back, for which record, and which notes it refuses. How
 * the write handlers fill it is tested in `./write-handlers.test.tsx`, and
 * what the inputs show for a noted file in `ImageInput.test.tsx` and
 * `GalleryInput.test.tsx` of `src/resources/`.
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { isStoredFor, noteStoredFile, storedFile } from "./stored-files"

/**
 * An invented PNG.
 *
 * @param name - the file's name.
 * @returns the file.
 */
const png = (name = "kep.png") => new File(["x"], name, { type: "image/png" })

describe("the stored files", () => {
  it("knows a noted file by its object, for its record only", () => {
    const file = png()
    expect(storedFile(file)).toBeUndefined()
    expect(isStoredFor(file, 7)).toBe(false)
    noteStoredFile(file, { path: "/posts", id: 7, address: "/storage/a.png" })
    expect(storedFile(file)).toEqual({
      path: "/posts",
      id: 7,
      address: "/storage/a.png",
    })
    expect(isStoredFor(file, 7)).toBe(true)
    // The same name and content is another choice.
    expect(storedFile(png())).toBeUndefined()
    // Another record, a create page without one, an id that ra-core has as
    // text.
    for (const id of [8, undefined, null, "7"]) {
      expect(isStoredFor(file, id)).toBe(false)
    }
  })

  it("takes the last note of a file", () => {
    const file = png()
    noteStoredFile(file, { path: "/posts", id: 7, address: "/a" })
    noteStoredFile(file, { path: "/posts", id: 8, address: "/b" })
    expect(storedFile(file)).toEqual({ path: "/posts", id: 8, address: "/b" })
    expect(isStoredFor(file, 7)).toBe(false)
  })

  it("keeps its own copy of a note", () => {
    const file = png()
    const where = { path: "/posts", id: 7, address: "/a" }
    noteStoredFile(file, where)
    where.id = 8
    expect(isStoredFor(file, 7)).toBe(true)
  })

  it.each([
    ["an id of 0", { path: "/posts", id: 0 }, /positive whole number; got 0/],
    ["a fraction", { path: "/posts", id: 1.5 }, /got 1\.5/],
    ["NaN", { path: "/posts", id: Number.NaN }, /got NaN/],
    ["a path without its /", { path: "posts", id: 7 }, /got "posts"/],
  ])("refuses a note with %s, and notes nothing", (_what, where, message) => {
    const file = png()
    expect(() => {
      noteStoredFile(file, { ...where, address: "/a" })
    }).toThrow(message)
    expect(storedFile(file)).toBeUndefined()
  })

  it("answers for every record id what it was given", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 1, max: Number.MAX_SAFE_INTEGER }),
        fc.integer({ min: 1, max: Number.MAX_SAFE_INTEGER }),
        (id, other) => {
          const file = png()
          noteStoredFile(file, { path: "/posts", id, address: "/a" })
          return (
            isStoredFor(file, id) && isStoredFor(file, other) === (id === other)
          )
        }
      )
    )
  })
})
