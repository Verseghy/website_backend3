// @vitest-environment node
import { describe, expect, it } from "vitest"

import { isHexColour } from "./hex-colour"

describe("isHexColour", () => {
  it.each(["#000000", "#FFFFFF", "#a1B2c3"])("accepts %s", (colour) => {
    expect(isHexColour(colour)).toBe(true)
  })

  it.each([
    "",
    "#",
    "#12345",
    "#1234567",
    "#12345g",
    " #123456",
    "#123456 ",
    "#123456\n",
    "red",
    null,
    undefined,
    123456,
  ])("refuses %j", (value) => {
    expect(isHexColour(value)).toBe(false)
  })
})
