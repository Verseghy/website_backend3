// @vitest-environment node
import { describe, expect, it } from "vitest"

import { createI18nProvider } from "@/i18n/provider"
import type { TypedTranslate } from "@/i18n/keys"

import { monthName, yearMonthName } from "./month-name"

const provider = createI18nProvider({ reportMissingKeys: true })

/** The admin's own Hungarian texts. */
const t: TypedTranslate = (key, values) => provider.translate(key, values)

describe("the names of the months", () => {
  it("are the Hungarian ones, January first", () => {
    const names = Array.from({ length: 12 }, (_, index) =>
      monthName(t, { year: 2026, month: index + 1 })
    )
    expect(names).toEqual([
      "január",
      "február",
      "március",
      "április",
      "május",
      "június",
      "július",
      "augusztus",
      "szeptember",
      "október",
      "november",
      "december",
    ])
  })

  it("follow the year in the name of a month of a year", () => {
    expect(yearMonthName(t, { year: 2026, month: 10 })).toBe("2026. október")
  })
})
