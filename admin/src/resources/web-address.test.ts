// @vitest-environment node
import { describe, expect, it } from "vitest"

import { isWebAddress } from "./web-address"

describe("isWebAddress", () => {
  it.each([
    "http://localhost:5150/information/menza",
    "https://verseghy-gimnazium.net/information/menza",
    "HTTPS://example.test/a",
  ])("takes the web address %s", (value) => {
    expect(isWebAddress(value)).toBe(true)
  })

  it.each([
    ["a script", "javascript:alert(1)"],
    ["a data address", "data:text/html,<p>a</p>"],
    ["a mail address", "mailto:a@example.test"],
    ["a relative path", "/information/menza"],
    ["no address", "menza"],
    ["empty text", ""],
    ["null", null],
    ["a number", 7],
  ])("refuses %s", (_what, value) => {
    expect(isWebAddress(value)).toBe(false)
  })
})
