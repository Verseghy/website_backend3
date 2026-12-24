import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  IMAGE_COLUMN_WIDTH,
  IMAGE_WIDTH_PRESETS,
  imageSize,
  isAltMissing,
} from "./image-attributes"

const RANGE = { min: 1, max: 5000 }

describe("the width presets", () => {
  it("are a quarter to the whole of the 700 px column (editor.md §4.3 row 8)", () => {
    expect(IMAGE_WIDTH_PRESETS).toEqual([175, 350, 525, 700])
    expect(IMAGE_COLUMN_WIDTH).toBe(700)
  })
})

describe("isAltMissing", () => {
  it.each<[string | null, boolean]>([
    [null, true],
    ["", true],
    ["  \n\t", true],
    [" ", true],
    ["kép", false],
    [" A díjazottak ", false],
  ])("judges %j as missing: %s", (alt, missing) => {
    expect(isAltMissing(alt)).toBe(missing)
  })

  it("is missing exactly when nothing but whitespace is left", () => {
    fc.assert(
      fc.property(fc.option(fc.string(), { nil: null }), (alt) => {
        expect(isAltMissing(alt)).toBe(alt === null || alt.trim() === "")
      })
    )
  })
})

describe("the white space that leaves an alt text missing", () => {
  // `is_trimmed` of the server's `src/domain/input.rs`, whose own test
  // (`the_trimmed_characters_are_ecmascripts`) holds the same list. The two
  // must agree, or a body that the editor lets through is refused.
  const TRIMMED_BY_THE_SERVER: readonly (readonly [number, number])[] = [
    [0x09, 0x0d],
    [0x20, 0x20],
    [0xa0, 0xa0], // no-break space
    [0x1680, 0x1680],
    [0x2000, 0x200a],
    [0x2028, 0x2029],
    [0x202f, 0x202f],
    [0x205f, 0x205f],
    [0x3000, 0x3000],
    [0xfeff, 0xfeff], // byte-order mark, once a zero-width no-break space
  ]

  it("is the server's, over every code unit", () => {
    const blank: number[] = []
    for (let code = 0; code <= 0xffff; code++) {
      if (isAltMissing(String.fromCharCode(code))) {
        blank.push(code)
      }
    }
    expect(blank).toEqual(
      TRIMMED_BY_THE_SERVER.flatMap(([first, last]) =>
        Array.from({ length: last - first + 1 }, (_, index) => first + index)
      )
    )
  })

  it.each([
    ["a next line", 0x85],
    ["a soft hyphen", 0xad],
    ["a Mongolian vowel separator", 0x180e],
    ["a zero-width space", 0x200b],
    ["a zero-width non-joiner", 0x200c],
    ["a zero-width joiner", 0x200d],
    ["a word joiner", 0x2060],
  ])("does not hold %s, which both sides take for a text", (_name, code) => {
    expect(isAltMissing(String.fromCharCode(code))).toBe(false)
  })
})

describe("imageSize", () => {
  it.each<[number | null, number | null, number | null, number | null]>([
    [350, 495 / 350, 350, 495],
    [350.5, 495 / 350, 351, 496],
    [175, 0.5, 175, 88],
    [350, null, 350, null],
    [null, 1.5, null, null],
    [0.2, 1, null, null],
    [700, 100, 700, null],
    [700, Number.NaN, 700, null],
  ])("sizes %s px at ratio %s as %s × %s", (width, ratio, w, h) => {
    expect(imageSize(width, ratio, RANGE)).toEqual({ width: w, height: h })
  })

  it("loads back the size it writes (a fixed point)", () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 1, max: 2000 }),
        fc.integer({ min: 1, max: 5000 }),
        fc.integer({ min: 1, max: 5000 }),
        (displayWidth, naturalWidth, naturalHeight) => {
          const first = imageSize(
            displayWidth,
            naturalHeight / naturalWidth,
            RANGE
          )
          // Loading reads the ratio back from the written attributes.
          const ratio =
            first.width !== null && first.height !== null
              ? first.height / first.width
              : null
          expect(imageSize(displayWidth, ratio, RANGE)).toEqual(
            ratio === null ? { width: first.width, height: null } : first
          )
        }
      )
    )
  })
})
