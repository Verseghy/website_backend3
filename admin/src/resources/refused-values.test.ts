/**
 * Which refusals of a save its inputs show, and which came too late for that
 * (`refused-values.ts`). The forms are tested with what they show:
 * `ResourceForms.refusal.test.tsx`, `site-settings/SiteSettingsPage.test.tsx`,
 * `canteen-weeks/CanteenWeekPage.test.tsx`, `src/auth/AccountPage.test.tsx` and
 * `src/auth/TwoFactorSection.test.tsx`.
 */
import fc from "fast-check"
import get from "lodash/get"
import { describe, expect, it } from "vitest"

import { placeNow, refusedBeforeChange, sortRefusals } from "./refused-values"

/** An invented image that was chosen in the browser. */
const png = (name: string) => new File(["x"], name, { type: "image/png" })

/** The phones that were sent. */
const PHONES = [
  { number: "76/1", label: "Porta" },
  { number: "76/x", label: null },
  { number: "76/3", label: null },
]

describe("placeNow", () => {
  it.each([
    ["is as it was sent", { title: "Sport" }, { title: "Sport" }, "title"],
    ["was changed", { title: "Sport" }, { title: "Sportnap" }, undefined],
    ["was emptied", { title: "Sport" }, { title: null }, undefined],
    // The form has no value for an input that nobody has filled.
    ["is still missing", { title: undefined }, {}, "title"],
    ["is a list as it was sent", { title: [1, 2] }, { title: [1, 2] }, "title"],
    ["is a changed list", { title: [1, 2] }, { title: [2] }, undefined],
  ])("finds an input whose value %s", (_what, sent, now, place) => {
    expect(placeNow("title", sent, now)).toBe(place)
  })

  it.each([
    ["nothing changed", PHONES, "phones.1.number"],
    [
      "the other input of the row was changed",
      PHONES.with(1, { number: "76/x", label: "Titkárság" }),
      "phones.1.number",
    ],
    ["the row above was taken out", PHONES.slice(1), "phones.0.number"],
    ["it was moved down", [PHONES[0], PHONES[2], PHONES[1]], "phones.2.number"],
    [
      "it was corrected",
      PHONES.with(1, { number: "7", label: null }),
      undefined,
    ],
    [
      "it was moved down, and its label was changed",
      [PHONES[0], PHONES[2], { number: "76/x", label: "Titkárság" }],
      "phones.2.number",
    ],
    [
      "the row above was taken out, and both labels were changed",
      [
        { number: "76/x", label: "Titkárság" },
        { number: "76/3", label: "Könyvtár" },
      ],
      "phones.0.number",
    ],
    [
      "two changed rows hold it, and nothing says which one was refused",
      [
        { number: "76/x", label: "Titkárság" },
        { number: "76/3", label: null },
        { number: "76/x", label: "Könyvtár" },
      ],
      undefined,
    ],
    ["its row was taken out", [PHONES[0], PHONES[2]], undefined],
    ["every row was taken out", [], undefined],
  ])("finds the refused number of a phone when %s", (_what, phones, place) => {
    expect(placeNow("phones.1.number", { phones: PHONES }, { phones })).toBe(
      place
    )
  })

  it("never takes another row that was sent for the refused one", () => {
    // The refused number was corrected, and another row has the same.
    const same = { number: "76/x", label: "Porta" }
    expect(
      placeNow(
        "phones.1.number",
        { phones: [...PHONES, same] },
        { phones: [...PHONES.with(1, { number: "76/2", label: null }), same] }
      )
    ).toBeUndefined()
  })

  it("tells the files of a gallery apart", () => {
    const [first, second] = [png("a.png"), png("b.png")]
    const sent = { images: ["/storage/1.png", first, second] }
    expect(placeNow("images.2", sent, { images: [first, second] })).toBe(
      "images.1"
    )
    expect(
      placeNow("images.2", sent, { images: [first, png("b.png")] })
    ).toBeUndefined()
  })

  it("takes the slots of a canteen day as one value", () => {
    const sent = { dish_ids: [12, 12, null] }
    expect(placeNow("dish_ids.1", sent, sent)).toBe("dish_ids.1")
    // The first of the two equal dishes was corrected.
    expect(
      placeNow("dish_ids.1", sent, { dish_ids: [14, 12, null] })
    ).toBeUndefined()
    const week = { days: [{ date: "2026-12-28", ...sent }] }
    expect(placeNow("days.0.dish_ids.1", week, week)).toBe("days.0.dish_ids.1")
    expect(
      placeNow("days.0.dish_ids.1", week, {
        days: [{ date: "2026-12-28", dish_ids: [14, 12, null] }],
      })
    ).toBeUndefined()
  })

  it.each([
    ["ends_at", "starts_at", "2026-10-26 18:00:00", "2026-10-27 19:00:00"],
    ["link", "kind", "https://example.org/", "internal_link"],
    ["page_id", "kind", 4, "page_link"],
    ["author_id", "published", null, true],
  ])(
    "takes a refused %s for changed once its %s has",
    (path, other, value, otherValue) => {
      const sent = { [path]: value, [other]: otherValue }
      expect(placeNow(path, sent, { ...sent, title: "Sport" })).toBe(path)
      expect(placeNow(path, sent, { ...sent, [other]: "" })).toBeUndefined()
      // The other one is refused for itself.
      expect(placeNow(other, sent, { ...sent, [path]: "" })).toBe(other)
    }
  )

  it("never takes a canteen day for another one with the same dishes", () => {
    const [monday, tuesday] = ["2026-12-28", "2026-12-29"]
    const sent = {
      days: [
        { date: monday, dish_ids: [12, null, null] },
        { date: tuesday, dish_ids: [12, null, null] },
      ],
    }
    const now = {
      days: [{ date: monday, dish_ids: [12, 14, null] }, sent.days[1]],
    }
    expect(placeNow("days.0.dish_ids", sent, now)).toBeUndefined()
    expect(placeNow("days.1.dish_ids", sent, now)).toBe("days.1.dish_ids")
    // Also when the other day got the same dishes during the save.
    const wednesday = { date: "2026-12-30", dish_ids: [14, 15, null] }
    expect(
      placeNow(
        "days.0.dish_ids",
        { days: [...sent.days, wednesday] },
        { days: [...now.days, { ...wednesday, dish_ids: [12, null, null] }] }
      )
    ).toBeUndefined()
  })

  it("leaves a refused body to its editor", () => {
    expect(placeNow("content", { content: "<p>a</p>" }, {})).toBe("content")
  })

  it("names a place only where the form holds the refused value, whatever was done to the rows", () => {
    const row = fc.record({
      // Few, so that rows often have the same.
      number: fc.constantFrom("76/1", "76/2", "76/x"),
      label: fc.option(fc.string({ maxLength: 1 })),
    })
    fc.assert(
      fc.property(
        fc.array(row, { minLength: 1, maxLength: 5 }),
        fc.array(row, { maxLength: 5 }),
        fc.nat(),
        fc.array(fc.nat({ max: 9 }), { maxLength: 8 }),
        (rows, others, pick, order) => {
          const refused = pick % rows.length
          // Rows that stay, are left out or come twice, and new ones.
          const all = [...rows, ...others]
          const phones = order.flatMap((place) => all[place] ?? [])
          const sent = { phones: rows }
          const now = { phones }
          const path = `phones.${String(refused)}.number`
          const place = placeNow(path, sent, now)
          if (place === undefined) {
            expect(phones).not.toContainEqual(rows[refused])
          } else {
            expect(place).toMatch(/^phones\.\d+\.number$/)
            expect(get(now, place)).toBe(get(sent, path))
          }
        }
      )
    )
  })
})

describe("sortRefusals", () => {
  it("sorts each refusal by what its input holds, those of a gallery's files too", () => {
    const [bad, worse] = [png("rossz1.png"), png("rossz2.png")]
    const sent = {
      title: "Sport",
      description: "Hírek",
      images: ["/storage/1.png", bad, worse],
    }
    const now = {
      ...sent,
      title: "Sportnap",
      images: ["/storage/1.png", worse],
    }
    expect(
      sortRefusals(
        {
          title: "errors.field_too_long",
          description: "errors.field_required",
          images: {
            1: "errors.image_not_allowed",
            2: "errors.image_too_large",
          },
        },
        sent,
        now
      )
    ).toEqual({
      atInputs: {
        description: "errors.field_required",
        "images.1": "errors.image_too_large",
      },
      late: [
        ["title", "errors.field_too_long"],
        ["images.1", "errors.image_not_allowed"],
      ],
    })
  })
})

describe("refusedBeforeChange", () => {
  it("names the input and gives the server's reason", () => {
    expect(refusedBeforeChange("Cím", "Kötelező mező.")).toEqual({
      kind: "key",
      key: "app.form.refused_before_change",
      values: { field: "Cím", message: "Kötelező mező." },
    })
  })
})
