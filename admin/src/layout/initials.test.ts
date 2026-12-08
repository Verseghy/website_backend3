import { describe, expect, it } from "vitest"

import { initials } from "./initials"

describe("initials", () => {
  it.each([
    ["Próba Szerkesztő", "PS"],
    ["Próba", "P"],
    // The first and the last word only.
    ["Próba-Minta Olga Ágnes", "PÁ"],
    ["  őri \t üllői\n", "ŐÜ"],
    // A decomposed accent, and a letter outside the BMP.
    ["Éva 𐐨a", "É𐐀"],
    ["(próba) „szerkesztő”", "PS"],
    ["Próba -", "P"],
    ["Próba 2", "P2"],
    ["", ""],
    [" – ", ""],
  ])("makes of %j the letters %j", (name, letters) => {
    expect(initials(name)).toBe(letters)
  })
})
