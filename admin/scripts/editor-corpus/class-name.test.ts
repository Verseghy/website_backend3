// @vitest-environment node
import { describe, expect, it } from "vitest"

import { className } from "./class-name"

/** Text that stands for a piece of a body. */
const MARKER = "Titkos-Piszkozat-7f3a"

class SchemaError extends Error {}

describe("className", () => {
  it.each([
    [new RangeError(MARKER), "RangeError"],
    [new SchemaError(MARKER), "SchemaError"],
    [new DOMException(MARKER, MARKER), "DOMException"],
    [
      Object.assign(new Error(MARKER), { code: "ERR_WORKER_OUT_OF_MEMORY" }),
      "ERR_WORKER_OUT_OF_MEMORY",
    ],
  ])("names the class of %o", (error, name) => {
    expect(className(error)).toBe(name)
  })

  it.each([
    ["a string", MARKER],
    ["nothing", undefined],
    ["null", null],
    ["an object without a class", Object.create(null)],
    [
      "a class whose name is a sentence",
      Object.create({ constructor: { name: `${MARKER} <p>` } }),
    ],
  ])("says unknown of %s", (_, thrown) => {
    expect(className(thrown)).toBe("unknown")
  })

  it("does not repeat what an error says of itself", () => {
    const error = Object.assign(new TypeError(MARKER), {
      name: MARKER,
      code: MARKER,
    })
    expect(className(error)).toBe("TypeError")
  })
})
