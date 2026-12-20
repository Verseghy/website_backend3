// @vitest-environment node
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import { CANTEEN_DAYS_RESOURCE } from "./canteen-days/canteen-day-handlers"
import { recordLabel } from "./record-label"

describe("recordLabel", () => {
  it("shows a canteen day's label as ADR 0021 §5 writes a day (D304)", () => {
    expect(recordLabel(CANTEEN_DAYS_RESOURCE, "2026-09-01")).toBe(
      "2026. 09. 01."
    )
    expect(recordLabel("canteen_days", "1999-12-31")).toBe("1999. 12. 31.")
  })

  it("keeps a canteen day's label that is no `YYYY-MM-DD` day", () => {
    // A name that a screen wrote already, as the list's own trash steps do.
    expect(recordLabel(CANTEEN_DAYS_RESOURCE, "2026. 09. 01.")).toBe(
      "2026. 09. 01."
    )
    expect(recordLabel(CANTEEN_DAYS_RESOURCE, "2026-09-01 ")).toBe(
      "2026-09-01 "
    )
  })

  it("shows every other type's label as the server sent it", () => {
    // A post or a dish may be named by a day, and stays so.
    expect(recordLabel("posts", "2026-09-01")).toBe("2026-09-01")
    expect(recordLabel("dishes", "Gulyásleves")).toBe("Gulyásleves")
    expect(recordLabel(null, "2026-09-01")).toBe("2026-09-01")
  })

  it("changes no label of another type, and formats every day of a canteen day", () => {
    fc.assert(
      fc.property(
        fc.string(),
        fc.string().filter((type) => type !== CANTEEN_DAYS_RESOURCE),
        (label, type) => {
          expect(recordLabel(type, label)).toBe(label)
        }
      )
    )
    fc.assert(
      fc.property(
        fc.date({
          min: new Date("0001-01-01T00:00:00Z"),
          max: new Date("9999-12-31T00:00:00Z"),
          noInvalidDate: true,
        }),
        (date) => {
          const iso = date.toISOString().slice(0, 10)
          const [year, month, day] = iso.split("-")
          expect(recordLabel(CANTEEN_DAYS_RESOURCE, iso)).toBe(
            `${year}. ${month}. ${day}.`
          )
        }
      )
    )
  })
})
